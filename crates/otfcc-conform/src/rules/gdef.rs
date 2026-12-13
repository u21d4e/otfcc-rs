//! Rules of the `GDEF` chapter.
use super::layout::{ClassDef, Coverage, Table};
use crate::sfnt::Sfnt;
use crate::{Document, Outcome, Requirement, Rule, Source};

const fn section(section: &'static str) -> Source {
    Source {
        document: Document::OpenType,
        chapter: "gdef",
        section,
    }
}

/// The header of the `GDEF` table. An offset of 0 is a table the font does
/// not have.
pub(crate) struct Gdef<'a> {
    table: Table<'a>,
    version: (u16, u16),
    pub glyph_classes: usize,
    attach_list: usize,
    lig_carets: usize,
    pub mark_classes: usize,
    pub mark_sets: usize,
}

/// A caret value table: its format, and its coordinate or point index.
type Caret = (u16, i32);

/// The Coverage table of a list, and what the list has for each covered
/// glyph. `None` when the font does not have the list.
type Listed<T> = Result<Option<(Coverage, Vec<Vec<T>>)>, Outcome>;

impl<'a> Gdef<'a> {
    pub fn find(font: &Sfnt<'a>) -> Result<Option<Self>, Outcome> {
        let Some(table) = Table::find(font, b"GDEF")? else {
            return Ok(None);
        };
        let version = (table.u16(0)?, table.u16(2)?);
        Ok(Some(Gdef {
            table,
            version,
            glyph_classes: table.offset(4)?,
            attach_list: table.offset(6)?,
            lig_carets: table.offset(8)?,
            mark_classes: table.offset(10)?,
            mark_sets: if version.1 >= 2 { table.offset(12)? } else { 0 },
        }))
    }

    /// The header, for a rule that has nothing to say without one.
    pub fn need(font: &Sfnt<'a>) -> Result<Self, Outcome> {
        Self::find(font)?
            .ok_or_else(|| Outcome::NotApplicable("the font has no 'GDEF' table".to_owned()))
    }

    /// The offset of each mark glyph set, when the font has a MarkGlyphSets
    /// table of format 1.
    fn mark_set_offsets(&self) -> Result<Option<Vec<usize>>, Outcome> {
        if self.mark_sets == 0 || self.table.u16(self.mark_sets)? != 1 {
            return Ok(None);
        }
        (0..usize::from(self.table.u16(self.mark_sets + 2)?))
            .map(|index| {
                let offset = self.table.u32(self.mark_sets + 4 + 4 * index)?;
                Ok(self
                    .mark_sets
                    .saturating_add(usize::try_from(offset).unwrap_or(usize::MAX)))
            })
            .collect::<Result<_, _>>()
            .map(Some)
    }

    pub fn mark_set_count(&self) -> Result<Option<u16>, Outcome> {
        Ok(match self.mark_set_offsets()? {
            Some(_) => Some(self.table.u16(self.mark_sets + 2)?),
            None => None,
        })
    }

    /// The Coverage table of the list at `at`, and the offset of each table
    /// the list has for a covered glyph.
    fn list(&self, at: usize) -> Result<(Coverage, Vec<usize>), Outcome> {
        let coverage = Coverage::read(&self.table, at + self.table.offset(at)?)?;
        let offsets = self.table.u16s(at + 4, self.table.u16(at + 2)?)?;
        let tables = offsets
            .into_iter()
            .map(|offset| at + usize::from(offset))
            .collect();
        Ok((coverage, tables))
    }

    /// The Coverage table of the AttachList, and the point indices of each
    /// AttachPoint table.
    fn attach_points(&self) -> Listed<u16> {
        if self.attach_list == 0 {
            return Ok(None);
        }
        let (coverage, tables) = self.list(self.attach_list)?;
        let points = tables
            .into_iter()
            .map(|at| self.table.u16s(at + 2, self.table.u16(at)?))
            .collect::<Result<_, _>>()?;
        Ok(Some((coverage, points)))
    }

    /// The Coverage table of the LigCaretList, and the caret values of each
    /// LigGlyph table.
    fn carets(&self) -> Listed<Caret> {
        if self.lig_carets == 0 {
            return Ok(None);
        }
        let (coverage, tables) = self.list(self.lig_carets)?;
        let mut ligatures = Vec::new();
        for ligature in tables {
            let offsets = self.table.u16s(ligature + 2, self.table.u16(ligature)?)?;
            let carets = offsets
                .into_iter()
                .map(|offset| {
                    let caret = ligature + usize::from(offset);
                    let value = self.table.u16(caret + 2)?;
                    Ok(match self.table.u16(caret)? {
                        format @ (1 | 3) => (format, i32::from(value.cast_signed())),
                        format => (format, i32::from(value)),
                    })
                })
                .collect::<Result<_, Outcome>>()?;
            ligatures.push(carets);
        }
        Ok(Some((coverage, ligatures)))
    }

    /// Where each Device or VariationIndex table of the caret values
    /// starts in the table.
    pub fn devices(&self) -> Result<Vec<usize>, Outcome> {
        if self.lig_carets == 0 {
            return Ok(Vec::new());
        }
        let mut devices = Vec::new();
        for ligature in self.list(self.lig_carets)?.1 {
            for offset in self.table.u16s(ligature + 2, self.table.u16(ligature)?)? {
                let caret = ligature + usize::from(offset);
                if self.table.u16(caret)? == 3 {
                    let device = self.table.offset(caret + 4)?;
                    if device != 0 {
                        devices.push(caret + device);
                    }
                }
            }
        }
        Ok(devices)
    }

    /// The Coverage tables of the table, each with where it is.
    pub fn coverages(&self) -> Result<Vec<(String, Coverage)>, Outcome> {
        let mut found = Vec::new();
        if let Some((coverage, _)) = self.attach_points()? {
            found.push(("the Coverage table of the AttachList".to_owned(), coverage));
        }
        if let Some((coverage, _)) = self.carets()? {
            found.push((
                "the Coverage table of the LigCaretList".to_owned(),
                coverage,
            ));
        }
        for (index, at) in self.mark_set_offsets()?.into_iter().flatten().enumerate() {
            found.push((
                format!("the mark glyph set {index}"),
                Coverage::read(&self.table, at)?,
            ));
        }
        Ok(found)
    }

    /// The ClassDef tables of the table, each with where it is.
    pub fn class_defs(&self) -> Result<Vec<(String, ClassDef)>, Outcome> {
        [
            ("the GlyphClassDef table", self.glyph_classes),
            ("the MarkAttachClassDef table", self.mark_classes),
        ]
        .into_iter()
        .filter(|(_, at)| *at != 0)
        .map(|(place, at)| Ok((place.to_owned(), ClassDef::read(&self.table, at)?)))
        .collect()
    }
}

pub(crate) const VERSION: Rule = Rule {
    id: "gdef/version",
    source: section("GDEF Header"),
    requirement: Requirement::Defined,
    summary: "The version is 1.0, 1.2 or 1.3.",
    quote: "Three versions are defined.",
    check: |font| {
        let (major, minor) = Gdef::need(font)?.version;
        Ok(if major == 1 && matches!(minor, 0 | 2 | 3) {
            Vec::new()
        } else {
            vec![format!("the version is {major}.{minor}")]
        })
    },
};

pub(crate) const GLYPH_CLASS_VALUES: Rule = Rule {
    id: "gdef/glyph-class-values",
    source: section("Glyph class definition table"),
    requirement: Requirement::Defined,
    summary: "The GlyphClassDef table assigns the classes 1 to 4.",
    quote: "with classes assigned to indicate specific glyph types, as follows",
    check: |font| {
        let gdef = Gdef::need(font)?;
        if gdef.glyph_classes == 0 {
            return Err(Outcome::NotApplicable(
                "the font has no GlyphClassDef table".to_owned(),
            ));
        }
        let classes: Vec<u16> = match ClassDef::read(&gdef.table, gdef.glyph_classes)? {
            ClassDef::Array(classes) => classes,
            ClassDef::Ranges(ranges) => ranges.iter().map(|range| range[2]).collect(),
            ClassDef::Unknown(format) => {
                return Err(Outcome::Undecided(format!(
                    "the GlyphClassDef table has the format {format}"
                )));
            }
        };
        let mut above: Vec<u16> = classes.into_iter().filter(|&class| class > 4).collect();
        above.sort_unstable();
        above.dedup();
        Ok(above
            .into_iter()
            .map(|class| format!("a glyph has the class {class}"))
            .collect())
    },
};

/// The failure of a list that has `tables` tables for the glyphs of
/// `coverage`.
fn matches_coverage(
    coverage: &Coverage,
    tables: usize,
    name: &str,
) -> Result<Vec<String>, Outcome> {
    let Some(covered) = coverage.len() else {
        return Err(Outcome::Undecided(format!(
            "the Coverage table of the {name} has an unknown format"
        )));
    };
    Ok(if covered == tables {
        Vec::new()
    } else {
        vec![format!(
            "the {name} has {tables} tables, and its Coverage table has {covered} glyphs"
        )]
    })
}

pub(crate) const ATTACH_POINTS_MATCH_COVERAGE: Rule = Rule {
    id: "gdef/attach-points-match-coverage",
    source: section("Attachment point list table"),
    requirement: Requirement::Defined,
    summary: "The AttachList has one AttachPoint table for each glyph of its Coverage table.",
    quote: "The array lists the AttachPoint tables, one for each glyph in the Coverage table",
    check: |font| {
        let Some((coverage, points)) = Gdef::need(font)?.attach_points()? else {
            return Err(Outcome::NotApplicable(
                "the font has no AttachList table".to_owned(),
            ));
        };
        matches_coverage(&coverage, points.len(), "AttachList")
    },
};

pub(crate) const ATTACH_POINTS_SORTED: Rule = Rule {
    id: "gdef/attach-points-sorted",
    source: section("Attachment point list table"),
    requirement: Requirement::Defined,
    summary: "The point indices of an AttachPoint table increase.",
    quote: "Array of contour point indices, in increasing numerical order.",
    check: |font| {
        let Some((_, points)) = Gdef::need(font)?.attach_points()? else {
            return Err(Outcome::NotApplicable(
                "the font has no AttachList table".to_owned(),
            ));
        };
        let mut failures = Vec::new();
        for (index, points) in points.iter().enumerate() {
            for pair in points.windows(2).filter(|pair| pair[0] >= pair[1]) {
                failures.push(format!(
                    "AttachPoint table {index}: the point {} comes before {}",
                    pair[0], pair[1]
                ));
            }
        }
        Ok(failures)
    },
};

/// The caret values of each ligature, and the Coverage table they are for.
fn carets(font: &Sfnt<'_>) -> Result<(Coverage, Vec<Vec<Caret>>), Outcome> {
    Gdef::need(font)?
        .carets()?
        .ok_or_else(|| Outcome::NotApplicable("the font has no LigCaretList table".to_owned()))
}

pub(crate) const LIG_GLYPHS_MATCH_COVERAGE: Rule = Rule {
    id: "gdef/lig-glyphs-match-coverage",
    source: section("Ligature caret list table"),
    requirement: Requirement::Defined,
    summary: "The LigCaretList has one LigGlyph table for each glyph of its Coverage table.",
    quote: "The array lists the LigGlyph tables, one for each ligature in the Coverage table",
    check: |font| {
        let (coverage, ligatures) = carets(font)?;
        matches_coverage(&coverage, ligatures.len(), "LigCaretList")
    },
};

pub(crate) const CARET_VALUE_FORMAT: Rule = Rule {
    id: "gdef/caret-value-format",
    source: section("Ligature caret list table"),
    requirement: Requirement::Defined,
    summary: "The format of a caret value table is 1, 2 or 3.",
    quote: "Three caret value table formats are defined.",
    check: |font| {
        let mut failures = Vec::new();
        for (index, ligature) in carets(font)?.1.iter().enumerate() {
            for (format, _) in ligature.iter().filter(|caret| !(1..=3).contains(&caret.0)) {
                failures.push(format!(
                    "LigGlyph table {index} has a caret value of the format {format}"
                ));
            }
        }
        Ok(failures)
    },
};

pub(crate) const CARET_VALUES_SORTED: Rule = Rule {
    id: "gdef/caret-values-sorted",
    source: section("Ligature caret list table"),
    requirement: Requirement::Defined,
    summary: "The caret values of a ligature are in order of increasing coordinate. A ligature with a caret at a contour point is not judged.",
    quote: "in increasing coordinate order",
    check: |font| {
        let mut failures = Vec::new();
        for (index, ligature) in carets(font)?.1.iter().enumerate() {
            if ligature.iter().any(|caret| !matches!(caret.0, 1 | 3)) {
                continue;
            }
            for pair in ligature.windows(2).filter(|pair| pair[0].1 > pair[1].1) {
                failures.push(format!(
                    "LigGlyph table {index}: the caret at {} comes before the one at {}",
                    pair[0].1, pair[1].1
                ));
            }
        }
        Ok(failures)
    },
};

pub(crate) const MARK_GLYPH_SETS_FORMAT: Rule = Rule {
    id: "gdef/mark-glyph-sets-format",
    source: section("Mark glyph sets table"),
    requirement: Requirement::Defined,
    summary: "The format of the MarkGlyphSets table is 1.",
    quote: "Format identifier — format = 1.",
    check: |font| {
        let gdef = Gdef::need(font)?;
        if gdef.mark_sets == 0 {
            return Err(Outcome::NotApplicable(
                "the font has no MarkGlyphSets table".to_owned(),
            ));
        }
        let format = gdef.table.u16(gdef.mark_sets)?;
        Ok(if format == 1 {
            Vec::new()
        } else {
            vec![format!("the format is {format}")]
        })
    },
};
