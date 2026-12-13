//! Rules of the `GSUB` chapter. The contextual subtables, of the lookup
//! types 5 and 6, are not read.
use super::layout::{Coverage, Layout, Table};
use crate::sfnt::Sfnt;
use crate::{Checked, Document, Outcome, Requirement, Rule, Source};

const fn section(section: &'static str) -> Source {
    Source {
        document: Document::OpenType,
        chapter: "gsub",
        section,
    }
}

const SINGLE: u16 = 1;
const MULTIPLE: u16 = 2;
const ALTERNATE: u16 = 3;
const LIGATURE: u16 = 4;
const EXTENSION: u16 = 7;
const REVERSE: u16 = 8;

/// A subtable of a lookup type other than 5, 6 and 7.
struct Subtable {
    place: String,
    /// The lookup type: that of the extension, for an extension subtable.
    kind: u16,
    format: u16,
    /// What a subtable of a format its type has holds.
    body: Option<Body>,
}

struct Body {
    coverage: Coverage,
    /// The Coverage tables of the backtrack and lookahead sequences.
    context: Vec<Coverage>,
    /// How many entries the subtable has for the covered glyphs. `None`
    /// for the format that computes the substitutes.
    entries: Option<usize>,
    /// The glyphCount of each Sequence table.
    sequences: Vec<u16>,
}

impl Body {
    /// The subtable at `at`, when the lookup type `kind` has `format`.
    fn read(table: &Table<'_>, at: usize, kind: u16, format: u16) -> Result<Option<Self>, Outcome> {
        if !matches!(
            (kind, format),
            (SINGLE, 1 | 2) | (MULTIPLE | ALTERNATE | LIGATURE | REVERSE, 1)
        ) {
            return Ok(None);
        }
        let mut body = Body {
            coverage: Coverage::read(table, at + table.offset(at + 2)?)?,
            context: Vec::new(),
            entries: None,
            sequences: Vec::new(),
        };
        match (kind, format) {
            (SINGLE, 1) => {}
            (REVERSE, _) => {
                let mut next = at + 4;
                for _ in 0..2 {
                    let offsets = table.u16s(next + 2, table.u16(next)?)?;
                    next += 2 + 2 * offsets.len();
                    for offset in offsets {
                        let coverage = Coverage::read(table, at + usize::from(offset))?;
                        body.context.push(coverage);
                    }
                }
                body.entries = Some(usize::from(table.u16(next)?));
            }
            _ => {
                let count = table.u16(at + 4)?;
                body.entries = Some(usize::from(count));
                if kind == MULTIPLE {
                    for offset in table.u16s(at + 6, count)? {
                        body.sequences.push(table.u16(at + usize::from(offset))?);
                    }
                }
            }
        }
        Ok(Some(body))
    }
}

struct Lookup {
    index: usize,
    kind: u16,
    /// The format and the extensionLookupType of each extension subtable.
    extensions: Vec<(u16, u16)>,
    subtables: Vec<Subtable>,
}

/// The lookups of the `GSUB` table, if the font has one.
fn find(font: &Sfnt<'_>) -> Result<Option<Vec<Lookup>>, Outcome> {
    let Some(table) = Table::find(font, b"GSUB")? else {
        return Ok(None);
    };
    let mut lookups = Vec::new();
    for (index, lookup) in Layout::read(&table)?.lookups.iter().enumerate() {
        let mut read = Lookup {
            index,
            kind: lookup.kind,
            extensions: Vec::new(),
            subtables: Vec::new(),
        };
        for (number, &at) in lookup.subtables.iter().enumerate() {
            let place = format!("subtable {number} of the GSUB lookup {index}");
            let (kind, at) = if lookup.kind == EXTENSION {
                let extension = (table.u16(at)?, table.u16(at + 2)?);
                read.extensions.push(extension);
                if extension.0 != 1 {
                    continue;
                }
                let offset = usize::try_from(table.u32(at + 4)?).unwrap_or(usize::MAX);
                (extension.1, at.saturating_add(offset))
            } else {
                (lookup.kind, at)
            };
            if matches!(kind, SINGLE | MULTIPLE | ALTERNATE | LIGATURE | REVERSE) {
                let format = table.u16(at)?;
                read.subtables.push(Subtable {
                    place,
                    kind,
                    format,
                    body: Body::read(&table, at, kind, format)?,
                });
            }
        }
        lookups.push(read);
    }
    Ok(Some(lookups))
}

fn lookups(font: &Sfnt<'_>) -> Result<Vec<Lookup>, Outcome> {
    find(font)?.ok_or_else(|| Outcome::NotApplicable("the font has no 'GSUB' table".to_owned()))
}

/// The Coverage tables of the subtables, each with where it is.
pub(crate) fn coverages(font: &Sfnt<'_>) -> Result<Option<Vec<(String, Coverage)>>, Outcome> {
    let Some(lookups) = find(font)? else {
        return Ok(None);
    };
    let mut found = Vec::new();
    for subtable in lookups.into_iter().flat_map(|lookup| lookup.subtables) {
        let Some(body) = subtable.body else {
            continue;
        };
        let place = subtable.place;
        found.push((format!("the Coverage table of {place}"), body.coverage));
        for (index, coverage) in body.context.into_iter().enumerate() {
            found.push((
                format!("the context Coverage table {index} of {place}"),
                coverage,
            ));
        }
    }
    Ok(Some(found))
}

pub(crate) const VERSION: Rule = Rule {
    id: "gsub/version",
    source: section("GSUB Header"),
    requirement: Requirement::Defined,
    summary: "The version is 1.0 or 1.1.",
    quote: "Major version of the GSUB table, = 1.",
    check: |font| {
        let gsub = font.need(b"GSUB", 4)?;
        let (major, minor) = (crate::sfnt::u16_at(gsub, 0), crate::sfnt::u16_at(gsub, 2));
        Ok(if major == 1 && minor <= 1 {
            Vec::new()
        } else {
            vec![format!("the version is {major}.{minor}")]
        })
    },
};

pub(crate) const LOOKUP_TYPE: Rule = Rule {
    id: "gsub/lookup-type",
    source: section("GSUB Table and OpenType Font Variations"),
    requirement: Requirement::Must,
    summary: "The type of a lookup must be one of the eight the chapter lists.",
    quote: "All subtables within a Lookup table must be of the same lookup type, as listed in the following table for the GsubLookupType enumeration",
    check: |font| {
        Ok(lookups(font)?
            .iter()
            .filter(|lookup| !(1..=8).contains(&lookup.kind))
            .map(|lookup| format!("the lookup {} has the type {}", lookup.index, lookup.kind))
            .collect())
    },
};

pub(crate) const SUBTABLE_FORMAT: Rule = Rule {
    id: "gsub/subtable-format",
    source: section("GSUB table structures"),
    requirement: Requirement::Defined,
    summary: "A subtable of the type 1 has the format 1 or 2, and one of the type 2, 3, 4 or 8 has the format 1.",
    quote: "Format identifier: format = 1.",
    check: |font| {
        Ok(lookups(font)?
            .iter()
            .flat_map(|lookup| &lookup.subtables)
            .filter(|subtable| subtable.body.is_none())
            .map(|subtable| {
                format!(
                    "{}, of the type {}, has the format {}",
                    subtable.place, subtable.kind, subtable.format
                )
            })
            .collect())
    },
};

/// The subtables of `kind` and `format` whose entries are not as many as
/// the glyphs of their Coverage table.
fn mismatched(font: &Sfnt<'_>, kind: u16, format: u16, entries: &str) -> Checked {
    let mut failures = Vec::new();
    for subtable in lookups(font)?.iter().flat_map(|lookup| &lookup.subtables) {
        if (subtable.kind, subtable.format) != (kind, format) {
            continue;
        }
        let Some(body) = &subtable.body else {
            continue;
        };
        if let (Some(listed), Some(covered)) = (body.entries, body.coverage.len())
            && listed != covered
        {
            failures.push(format!(
                "{} has {listed} {entries}, and its Coverage table has {covered} glyphs",
                subtable.place
            ));
        }
    }
    Ok(failures)
}

pub(crate) const SINGLE_SUBSTITUTES_MATCH_COVERAGE: Rule = Rule {
    id: "gsub/single-substitutes-match-coverage",
    source: section("Single substitution format 2"),
    requirement: Requirement::Must,
    summary: "A SingleSubst subtable of format 2 must have a substitute for each glyph of its Coverage table.",
    quote: "The substituteGlyphIDs array must contain the same number of glyph indices as the Coverage table, and the glyphs must be ordered to match the order of corresponding input glyphs in the Coverage table.",
    check: |font| mismatched(font, SINGLE, 2, "substitutes"),
};

pub(crate) const SEQUENCE_GLYPH_COUNT: Rule = Rule {
    id: "gsub/sequence-glyph-count",
    source: section("Multiple substitution format 1"),
    requirement: Requirement::Must,
    summary: "A Sequence table must have at least one glyph.",
    quote: "The glyphCount value must always be greater than 0.",
    check: |font| {
        let mut failures = Vec::new();
        for subtable in lookups(font)?.iter().flat_map(|lookup| &lookup.subtables) {
            let Some(body) = &subtable.body else {
                continue;
            };
            let empty = body.sequences.iter().filter(|&&count| count == 0).count();
            if empty != 0 {
                failures.push(format!(
                    "{} has {empty} Sequence tables with no glyph",
                    subtable.place
                ));
            }
        }
        Ok(failures)
    },
};

pub(crate) const SEQUENCES_MATCH_COVERAGE: Rule = Rule {
    id: "gsub/sequences-match-coverage",
    source: section("Multiple substitution format 1"),
    requirement: Requirement::Defined,
    summary: "A MultipleSubst subtable has a Sequence table for each glyph of its Coverage table.",
    quote: "For each input glyph listed in the Coverage table, a Sequence table defines the output glyphs.",
    check: |font| mismatched(font, MULTIPLE, 1, "Sequence tables"),
};

pub(crate) const ALTERNATE_SETS_MATCH_COVERAGE: Rule = Rule {
    id: "gsub/alternate-sets-match-coverage",
    source: section("Alternate substitution format 1"),
    requirement: Requirement::Defined,
    summary: "An AlternateSubst subtable has an AlternateSet table for each glyph of its Coverage table.",
    quote: "For each glyph in the Coverage table, an AlternateSet subtable contains a count of the alternative glyphs and an array of their glyph indices.",
    check: |font| mismatched(font, ALTERNATE, 1, "AlternateSet tables"),
};

pub(crate) const LIGATURE_SETS_MATCH_COVERAGE: Rule = Rule {
    id: "gsub/ligature-sets-match-coverage",
    source: section("Ligature substitution format 1"),
    requirement: Requirement::Defined,
    summary: "A LigatureSubst subtable has a LigatureSet table for each glyph of its Coverage table.",
    quote: "A LigatureSet table, one for each covered glyph, specifies all the ligature sequences that begin with the covered glyph.",
    check: |font| mismatched(font, LIGATURE, 1, "LigatureSet tables"),
};

/// The lookups of the type 7, each with its extension subtables.
fn extensions(font: &Sfnt<'_>) -> Result<Vec<Lookup>, Outcome> {
    let mut lookups = lookups(font)?;
    lookups.retain(|lookup| lookup.kind == EXTENSION);
    if lookups.is_empty() {
        return Err(Outcome::NotApplicable(
            "'GSUB' has no lookup of the type 7".to_owned(),
        ));
    }
    Ok(lookups)
}

pub(crate) const EXTENSION_FORMAT: Rule = Rule {
    id: "gsub/extension-format",
    source: section("Substitution extension format 1"),
    requirement: Requirement::Defined,
    summary: "The format of an extension subtable is 1.",
    quote: "Format identifier. Set to 1.",
    check: |font| {
        let mut failures = Vec::new();
        for lookup in extensions(font)? {
            for (number, (format, _)) in lookup.extensions.iter().enumerate() {
                if *format != 1 {
                    failures.push(format!(
                        "subtable {number} of the lookup {} has the format {format}",
                        lookup.index
                    ));
                }
            }
        }
        Ok(failures)
    },
};

pub(crate) const EXTENSION_LOOKUP_TYPE: Rule = Rule {
    id: "gsub/extension-lookup-type",
    source: section("Substitution extension format 1"),
    requirement: Requirement::Must,
    summary: "The extensionLookupType must not be 7.",
    quote: "The extensionLookupType field must be set to any lookup type other than 7.",
    check: |font| {
        Ok(extensions(font)?
            .iter()
            .filter(|lookup| lookup.extensions.iter().any(|extension| extension.1 == 7))
            .map(|lookup| {
                format!(
                    "the lookup {} has an extension subtable of the type 7",
                    lookup.index
                )
            })
            .collect())
    },
};

pub(crate) const EXTENSION_TYPES_SAME: Rule = Rule {
    id: "gsub/extension-types-same",
    source: section("Substitution extension format 1"),
    requirement: Requirement::Must,
    summary: "The extension subtables of a lookup must have the same extensionLookupType.",
    quote: "If a lookup table uses extension subtables, then all of the extension subtables must have the same extensionLookupType.",
    check: |font| {
        let mut failures = Vec::new();
        for lookup in extensions(font)? {
            let mut kinds: Vec<u16> = lookup.extensions.iter().map(|e| e.1).collect();
            kinds.sort_unstable();
            kinds.dedup();
            if kinds.len() > 1 {
                failures.push(format!(
                    "the lookup {} has extension subtables of the types {kinds:?}",
                    lookup.index
                ));
            }
        }
        Ok(failures)
    },
};

pub(crate) const REVERSE_SUBSTITUTES_MATCH_COVERAGE: Rule = Rule {
    id: "gsub/reverse-substitutes-match-coverage",
    source: section(
        "Reverse chained contexts single substitution format 1: coverage-based glyph contexts",
    ),
    requirement: Requirement::Must,
    summary: "A ReverseChainSingleSubst subtable must have a substitute for each glyph of its Coverage table.",
    quote: "It also contains an array of substitute glyph indices (substituteGlyphIDs), which are substitutions for glyphs in the Coverage table, and a count of glyphs in the substituteGlyphIDs array. The substituteGlyphIDs array must contain the same number of glyph indices as the Coverage table.",
    check: |font| mismatched(font, REVERSE, 1, "substitutes"),
};
