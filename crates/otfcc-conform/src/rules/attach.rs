//! Rules of the `GPOS` chapter on the attachment subtables, of the lookup
//! types 3 to 6, and on their Anchor and MarkArray tables.
use std::collections::BTreeMap;

use super::layout::{Coverage, Table, resolved};
use crate::sfnt::Sfnt;
use crate::{Checked, Document, Outcome, Requirement, Rule, Source};

const fn section(section: &'static str) -> Source {
    Source {
        document: Document::OpenType,
        chapter: "gpos",
        section,
    }
}

const CURSIVE: u16 = 3;
const MARK_BASE: u16 = 4;
const MARK_LIGATURE: u16 = 5;
const MARK_MARK: u16 = 6;
const EXTENSION: u16 = 9;

/// An attachment subtable of the format 1.
struct Attachment {
    place: String,
    kind: u16,
    /// The Coverage table of a CursivePos subtable, or the two of the
    /// other subtables: that of the marks, then that of the glyphs they
    /// attach to.
    coverages: Vec<Coverage>,
    /// How many EntryExit records, BaseRecords, LigatureAttach tables or
    /// Mark2 records the subtable has.
    entries: usize,
    class_count: u16,
    /// The class of each MarkRecord.
    mark_classes: Vec<u16>,
    /// How many Anchor tables the subtable has of each format.
    anchors: BTreeMap<u16, usize>,
    /// Where each Device or VariationIndex table of the Anchor tables
    /// starts in the table.
    devices: Vec<usize>,
}

impl Attachment {
    /// Counts the Anchor table at `offset` from `base`, unless the offset
    /// is NULL.
    fn anchor(&mut self, table: &Table<'_>, base: usize, offset: usize) -> Result<(), Outcome> {
        if offset == 0 {
            return Ok(());
        }
        let at = base + offset;
        let format = table.u16(at)?;
        *self.anchors.entry(format).or_default() += 1;
        if format == 3 {
            for field in [at + 6, at + 8] {
                let device = table.offset(field)?;
                if device != 0 {
                    self.devices.push(at + device);
                }
            }
        }
        Ok(())
    }

    /// Counts the Anchor tables of the `count` offsets at `at`, which are
    /// from `base`.
    fn anchors(
        &mut self,
        table: &Table<'_>,
        base: usize,
        at: usize,
        count: usize,
    ) -> Result<(), Outcome> {
        for index in 0..count {
            self.anchor(table, base, table.offset(at + 2 * index)?)?;
        }
        Ok(())
    }

    fn read(table: &Table<'_>, place: String, kind: u16, at: usize) -> Result<Self, Outcome> {
        let mut read = Attachment {
            place,
            kind,
            coverages: vec![Coverage::read(table, at + table.offset(at + 2)?)?],
            entries: 0,
            class_count: 0,
            mark_classes: Vec::new(),
            anchors: BTreeMap::new(),
            devices: Vec::new(),
        };
        if kind == CURSIVE {
            read.entries = usize::from(table.u16(at + 4)?);
            read.anchors(table, at, at + 6, 2 * read.entries)?;
            return Ok(read);
        }
        read.coverages
            .push(Coverage::read(table, at + table.offset(at + 4)?)?);
        read.class_count = table.u16(at + 6)?;
        let classes = usize::from(read.class_count);
        let marks = at + table.offset(at + 8)?;
        for index in 0..usize::from(table.u16(marks)?) {
            let record = marks + 2 + 4 * index;
            read.mark_classes.push(table.u16(record)?);
            read.anchor(table, marks, table.offset(record + 2)?)?;
        }
        let array = at + table.offset(at + 10)?;
        read.entries = usize::from(table.u16(array)?);
        if kind != MARK_LIGATURE {
            read.anchors(table, array, array + 2, read.entries * classes)?;
            return Ok(read);
        }
        for index in 0..read.entries {
            let attach = array + table.offset(array + 2 + 2 * index)?;
            let components = usize::from(table.u16(attach)?);
            read.anchors(table, attach, attach + 2, components * classes)?;
        }
        Ok(read)
    }
}

/// The attachment subtables of the format 1 of the `GPOS` table, if the
/// font has one.
fn find(font: &Sfnt<'_>) -> Result<Option<Vec<Attachment>>, Outcome> {
    let Some(table) = Table::find(font, b"GPOS")? else {
        return Ok(None);
    };
    let mut found = Vec::new();
    for subtable in resolved(&table, EXTENSION)?
        .into_iter()
        .flat_map(|lookup| lookup.subtables)
    {
        if (CURSIVE..=MARK_MARK).contains(&subtable.kind) && table.u16(subtable.at)? == 1 {
            found.push(Attachment::read(
                &table,
                subtable.place,
                subtable.kind,
                subtable.at,
            )?);
        }
    }
    Ok(Some(found))
}

/// The Coverage tables of the attachment subtables, each with where it is.
pub(crate) fn coverages(font: &Sfnt<'_>) -> Result<Option<Vec<(String, Coverage)>>, Outcome> {
    Ok(find(font)?.map(|found| {
        let mut coverages = Vec::new();
        for attachment in found {
            let place = attachment.place;
            for (index, coverage) in attachment.coverages.into_iter().enumerate() {
                coverages.push((format!("the Coverage table {index} of {place}"), coverage));
            }
        }
        coverages
    }))
}

/// Where each Device or VariationIndex table of the Anchor tables starts
/// in the `GPOS` table.
pub(crate) fn devices(font: &Sfnt<'_>) -> Result<Vec<usize>, Outcome> {
    Ok(find(font)?
        .into_iter()
        .flatten()
        .flat_map(|attachment| attachment.devices)
        .collect())
}

/// What `report` says of each attachment subtable of one of `kinds`.
fn each(font: &Sfnt<'_>, kinds: &[u16], report: fn(&Attachment) -> Vec<String>) -> Checked {
    let Some(mut found) = find(font)? else {
        return Err(Outcome::NotApplicable(
            "the font has no 'GPOS' table".to_owned(),
        ));
    };
    found.retain(|attachment| kinds.contains(&attachment.kind));
    if found.is_empty() {
        return Err(Outcome::NotApplicable(format!(
            "'GPOS' has no subtable of the format 1 of the lookup types {kinds:?}"
        )));
    }
    Ok(found.iter().flat_map(report).collect())
}

/// The failure of a subtable whose `entries` are not as many as the
/// glyphs of its last Coverage table.
fn entries(attachment: &Attachment, what: &str) -> Vec<String> {
    match attachment.coverages.last().and_then(Coverage::len) {
        Some(glyphs) if glyphs != attachment.entries => vec![format!(
            "{} has {} {what}, and its Coverage table has {glyphs} glyphs",
            attachment.place, attachment.entries
        )],
        _ => Vec::new(),
    }
}

const MARKS: &[u16] = &[MARK_BASE, MARK_LIGATURE, MARK_MARK];

pub(crate) const ENTRY_EXITS_MATCH_COVERAGE: Rule = Rule {
    id: "gpos/entry-exits-match-coverage",
    source: section("Cursive attachment positioning format 1"),
    requirement: Requirement::Defined,
    summary: "A CursivePos subtable has one EntryExit record for each glyph of its Coverage table.",
    quote: "In addition, the subtable contains an array of EntryExit records: one for each glyph listed in the Coverage table, sorted in Coverage index order.",
    check: |font| {
        each(font, &[CURSIVE], |found| {
            entries(found, "EntryExit records")
        })
    },
};

pub(crate) const MARK_RECORDS_MATCH_COVERAGE: Rule = Rule {
    id: "gpos/mark-records-match-coverage",
    source: section("Lookup type 4 subtable: mark-to-base attachment positioning"),
    requirement: Requirement::Defined,
    summary: "A MarkArray table has one MarkRecord for each glyph of the mark Coverage table of its subtable.",
    quote: "Then, for every mark in the Coverage table, the MarkArray table has a corresponding MarkRecord that defines the anchor and class assignment for the mark.",
    check: |font| {
        each(font, MARKS, |found| {
            match found.coverages.first().and_then(Coverage::len) {
                Some(glyphs) if glyphs != found.mark_classes.len() => vec![format!(
                    "{} has {} MarkRecords, and its mark Coverage table has {glyphs} glyphs",
                    found.place,
                    found.mark_classes.len()
                )],
                _ => Vec::new(),
            }
        })
    },
};

pub(crate) const MARK_CLASS: Rule = Rule {
    id: "gpos/mark-class",
    source: section("Mark array table"),
    requirement: Requirement::Defined,
    summary: "The class of a MarkRecord is less than the markClassCount of its subtable.",
    quote: "The GPOS subtables that refer to MarkArray tables use the class assignments for indexing zero-based arrays that contain data for each mark class.",
    check: |font| {
        each(font, MARKS, |found| {
            let beyond = found
                .mark_classes
                .iter()
                .filter(|&&class| class >= found.class_count)
                .count();
            let Some(highest) = found.mark_classes.iter().max().filter(|_| beyond > 0) else {
                return Vec::new();
            };
            vec![format!(
                "{} has the markClassCount {}, and {beyond} of its MarkRecords have a class up to {highest}",
                found.place, found.class_count
            )]
        })
    },
};

pub(crate) const BASE_RECORDS_MATCH_COVERAGE: Rule = Rule {
    id: "gpos/base-records-match-coverage",
    source: section("Mark-to-base attachment positioning format 1"),
    requirement: Requirement::Defined,
    summary: "A BaseArray table has one BaseRecord for each glyph of the base Coverage table.",
    quote: "Each base glyph in the baseCoverage table has a BaseRecord.",
    check: |font| each(font, &[MARK_BASE], |found| entries(found, "BaseRecords")),
};

pub(crate) const LIGATURE_ATTACHES_MATCH_COVERAGE: Rule = Rule {
    id: "gpos/ligature-attaches-match-coverage",
    source: section("Mark-to-ligature attachment positioning format 1"),
    requirement: Requirement::Defined,
    summary: "A LigatureArray table has one LigatureAttach table for each glyph of the ligature Coverage table.",
    quote: "The ligatureAttachOffsets array lists the offsets to LigatureAttach tables, one for each ligature glyph listed in the ligatureCoverage table, in the same order as the ligatureCoverage index.",
    check: |font| {
        each(font, &[MARK_LIGATURE], |found| {
            entries(found, "LigatureAttach tables")
        })
    },
};

pub(crate) const MARK2_RECORDS_MATCH_COVERAGE: Rule = Rule {
    id: "gpos/mark2-records-match-coverage",
    source: section("Mark-to-mark attachment positioning format 1"),
    requirement: Requirement::Defined,
    summary: "A Mark2Array table has one Mark2 record for each glyph of the mark2 Coverage table.",
    quote: "The Mark2Array table contains one Mark2 record for each mark2 glyph listed in the mark2Coverage table.",
    check: |font| each(font, &[MARK_MARK], |found| entries(found, "Mark2 records")),
};

pub(crate) const ANCHOR_FORMAT: Rule = Rule {
    id: "gpos/anchor-format",
    source: section("Anchor table"),
    requirement: Requirement::Defined,
    summary: "The format of an Anchor table is 1, 2 or 3.",
    quote: "To describe an anchor point, an Anchor table can use one of three formats.",
    check: |font| {
        each(
            font,
            &[CURSIVE, MARK_BASE, MARK_LIGATURE, MARK_MARK],
            |found| {
                found
                    .anchors
                    .iter()
                    .filter(|&(format, _)| !(1..=3).contains(format))
                    .map(|(format, count)| {
                        format!(
                            "{} has {count} Anchor tables of the format {format}",
                            found.place
                        )
                    })
                    .collect()
            },
        )
    },
};
