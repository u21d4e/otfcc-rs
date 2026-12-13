//! Rules of the `GPOS` chapter. [`super::context`] reads the contextual
//! subtables, of the lookup types 7 and 8, and [`super::attach`] the
//! attachment subtables, of the lookup types 3 to 6.
use super::layout::{
    ClassDef, Coverage, Table, extension_format, extension_lookup_type, extension_types_same,
    resolved,
};
use crate::sfnt::{Sfnt, u16_at};
use crate::{Checked, Document, Outcome, Requirement, Rule, Source};

const fn section(section: &'static str) -> Source {
    Source {
        document: Document::OpenType,
        chapter: "gpos",
        section,
    }
}

const SINGLE: u16 = 1;
const PAIR: u16 = 2;
const EXTENSION: u16 = 9;

/// A subtable of a lookup type from 1 to 6.
struct Subtable {
    place: String,
    /// The lookup type: that of the extension, for an extension subtable.
    kind: u16,
    format: u16,
    /// Whether the lookup type has the format.
    known: bool,
    /// What a SinglePos or PairPos subtable of a known format holds.
    body: Option<Body>,
}

pub(crate) struct Body {
    pub coverage: Coverage,
    /// The two ClassDef tables of a PairPosFormat2 subtable.
    pub class_defs: Vec<ClassDef>,
    /// The ValueFormat of a SinglePos subtable, or the two of a PairPos
    /// subtable.
    value_formats: Vec<u16>,
    /// How many ValueRecords or PairSet tables the subtable has for the
    /// covered glyphs. `None` for the formats that have one for them all.
    entries: Option<usize>,
    /// The second glyphs of each PairSet table.
    pair_sets: Vec<Vec<u16>>,
    /// For a PairPosFormat2 subtable, class1Count and class2Count, each
    /// with the highest class of its ClassDef table: 0 for a table the
    /// subtable does not have, and `None` for one of an unknown format.
    classes: Vec<(u16, Option<u16>)>,
    /// Where each Device or VariationIndex table of the ValueRecords
    /// starts in the table.
    pub devices: Vec<usize>,
}

/// Adds to `devices` where the Device tables of the ValueRecord of
/// `format` at `at` start: its offsets are from `base`.
fn value_devices(
    table: &Table<'_>,
    base: usize,
    at: usize,
    format: u16,
    devices: &mut Vec<usize>,
) -> Result<(), Outcome> {
    let mut field = at;
    for bit in 0..8 {
        if format & (1 << bit) == 0 {
            continue;
        }
        if bit >= 4 {
            let offset = table.offset(field)?;
            if offset != 0 {
                devices.push(base + offset);
            }
        }
        field += 2;
    }
    Ok(())
}

const DEVICES: u16 = 0x00F0;

/// The size in bytes of a ValueRecord of `format`.
fn value_size(format: u16) -> usize {
    2 * (format & 0x00FF).count_ones() as usize
}

impl Body {
    fn read(table: &Table<'_>, at: usize, kind: u16, format: u16) -> Result<Self, Outcome> {
        let mut body = Body {
            coverage: Coverage::read(table, at + table.offset(at + 2)?)?,
            class_defs: Vec::new(),
            value_formats: vec![table.u16(at + 4)?],
            entries: None,
            pair_sets: Vec::new(),
            classes: Vec::new(),
            devices: Vec::new(),
        };
        let first = body.value_formats[0];
        if kind == SINGLE {
            let records = if format == 2 {
                let records = usize::from(table.u16(at + 6)?);
                body.entries = Some(records);
                (0..records)
                    .map(|index| at + 8 + value_size(first) * index)
                    .collect()
            } else {
                vec![at + 6]
            };
            if first & DEVICES != 0 {
                for record in records {
                    value_devices(table, at, record, first, &mut body.devices)?;
                }
            }
            return Ok(body);
        }
        let second = table.u16(at + 6)?;
        body.value_formats.push(second);
        let has_devices = (first | second) & DEVICES != 0;
        if format == 2 {
            for field in [at + 8, at + 10] {
                let count = table.u16(field + 4)?;
                let offset = table.offset(field)?;
                if offset == 0 {
                    body.classes.push((count, Some(0)));
                    continue;
                }
                let class_def = ClassDef::read(table, at + offset)?;
                body.classes.push((count, class_def.highest()));
                body.class_defs.push(class_def);
            }
            if has_devices {
                let records = usize::from(table.u16(at + 12)?) * usize::from(table.u16(at + 14)?);
                let size = value_size(first) + value_size(second);
                for index in 0..records {
                    let record = at + 16 + size * index;
                    value_devices(table, at, record, first, &mut body.devices)?;
                    let record = record + value_size(first);
                    value_devices(table, at, record, second, &mut body.devices)?;
                }
            }
            return Ok(body);
        }
        let record = 2 + body
            .value_formats
            .iter()
            .copied()
            .map(value_size)
            .sum::<usize>();
        let sets = table.u16s(at + 10, table.u16(at + 8)?)?;
        body.entries = Some(sets.len());
        for offset in sets {
            let set = at + usize::from(offset);
            let glyphs: Vec<u16> = (0..usize::from(table.u16(set)?))
                .map(|index| table.u16(set + 2 + record * index))
                .collect::<Result<_, _>>()?;
            if has_devices {
                for index in 0..glyphs.len() {
                    let values = set + 4 + record * index;
                    value_devices(table, set, values, first, &mut body.devices)?;
                    let values = values + value_size(first);
                    value_devices(table, set, values, second, &mut body.devices)?;
                }
            }
            body.pair_sets.push(glyphs);
        }
        Ok(body)
    }
}

struct Lookup {
    index: usize,
    kind: u16,
    subtables: Vec<Subtable>,
}

/// The lookups of the `GPOS` table, if the font has one.
fn find(font: &Sfnt<'_>) -> Result<Option<Vec<Lookup>>, Outcome> {
    let Some(table) = Table::find(font, b"GPOS")? else {
        return Ok(None);
    };
    let mut lookups = Vec::new();
    for lookup in resolved(&table, EXTENSION)? {
        let mut subtables = Vec::new();
        for subtable in lookup.subtables {
            let (kind, at) = (subtable.kind, subtable.at);
            if !(1..=6).contains(&kind) {
                continue;
            }
            let format = table.u16(at)?;
            let known = format == 1 || (format == 2 && matches!(kind, SINGLE | PAIR));
            let body = if known && matches!(kind, SINGLE | PAIR) {
                Some(Body::read(&table, at, kind, format)?)
            } else {
                None
            };
            subtables.push(Subtable {
                place: subtable.place,
                kind,
                format,
                known,
                body,
            });
        }
        lookups.push(Lookup {
            index: lookup.index,
            kind: lookup.kind,
            subtables,
        });
    }
    Ok(Some(lookups))
}

fn lookups(font: &Sfnt<'_>) -> Result<Vec<Lookup>, Outcome> {
    find(font)?.ok_or_else(|| Outcome::NotApplicable("the font has no 'GPOS' table".to_owned()))
}

/// The SinglePos and PairPos subtables, each with where it is.
pub(crate) fn bodies(font: &Sfnt<'_>) -> Result<Option<Vec<(String, Body)>>, Outcome> {
    Ok(find(font)?.map(|lookups| {
        lookups
            .into_iter()
            .flat_map(|lookup| lookup.subtables)
            .filter_map(|subtable| Some((subtable.place, subtable.body?)))
            .collect()
    }))
}

/// What `report` says of each SinglePos and PairPos subtable of `kind`.
fn each(
    font: &Sfnt<'_>,
    kind: Option<u16>,
    report: fn(&str, u16, &Body) -> Vec<String>,
) -> Checked {
    let mut failures = Vec::new();
    for subtable in lookups(font)?.iter().flat_map(|lookup| &lookup.subtables) {
        if let Some(body) = &subtable.body
            && kind.is_none_or(|kind| kind == subtable.kind)
        {
            failures.extend(report(&subtable.place, subtable.format, body));
        }
    }
    Ok(failures)
}

pub(crate) const VERSION: Rule = Rule {
    id: "gpos/version",
    source: section("GPOS Header"),
    requirement: Requirement::Defined,
    summary: "The version is 1.0 or 1.1.",
    quote: "Two versions are defined.",
    check: |font| {
        let gpos = font.need(b"GPOS", 4)?;
        let (major, minor) = (u16_at(gpos, 0), u16_at(gpos, 2));
        Ok(if major == 1 && minor <= 1 {
            Vec::new()
        } else {
            vec![format!("the version is {major}.{minor}")]
        })
    },
};

pub(crate) const LOOKUP_TYPE: Rule = Rule {
    id: "gpos/lookup-type",
    source: section("GPOS Table and OpenType Font Variations"),
    requirement: Requirement::Must,
    summary: "The type of a lookup must be one of the nine the chapter lists.",
    quote: "All subtables within a Lookup table must be of the same lookup type, as listed in the following table for the GposLookupType enumeration",
    check: |font| {
        Ok(lookups(font)?
            .iter()
            .filter(|lookup| !(1..=9).contains(&lookup.kind))
            .map(|lookup| format!("the lookup {} has the type {}", lookup.index, lookup.kind))
            .collect())
    },
};

pub(crate) const SUBTABLE_FORMAT: Rule = Rule {
    id: "gpos/subtable-format",
    source: section("GPOS table structures"),
    requirement: Requirement::Defined,
    summary: "A subtable of the type 1 or 2 has the format 1 or 2, and one of the type 3, 4, 5 or 6 has the format 1.",
    quote: "Format identifier — format = 1.",
    check: |font| {
        Ok(lookups(font)?
            .iter()
            .flat_map(|lookup| &lookup.subtables)
            .filter(|subtable| !subtable.known)
            .map(|subtable| {
                format!(
                    "{}, of the type {}, has the format {}",
                    subtable.place, subtable.kind, subtable.format
                )
            })
            .collect())
    },
};

pub(crate) const VALUE_FORMAT_RESERVED: Rule = Rule {
    id: "gpos/value-format-reserved",
    source: section("Value record"),
    requirement: Requirement::Defined,
    summary: "Bits 8 to 15 of a ValueFormat are reserved and set to 0.",
    quote: "For future use (set to zero).",
    check: |font| {
        each(font, None, |place, _, body| {
            body.value_formats
                .iter()
                .filter(|&&format| format & 0xFF00 != 0)
                .map(|format| format!("{place} has the ValueFormat 0x{format:04X}"))
                .collect()
        })
    },
};

/// The failure of a subtable of format `expected` whose entries are not as
/// many as the glyphs of its Coverage table.
fn mismatched(place: &str, format: u16, expected: u16, body: &Body, entries: &str) -> Vec<String> {
    match (body.entries, body.coverage.len()) {
        (Some(listed), Some(covered)) if format == expected && listed != covered => vec![format!(
            "{place} has {listed} {entries}, and its Coverage table has {covered} glyphs"
        )],
        _ => Vec::new(),
    }
}

pub(crate) const SINGLE_VALUES_MATCH_COVERAGE: Rule = Rule {
    id: "gpos/single-values-match-coverage",
    source: section("Single adjustment positioning format 2: array of positioning values"),
    requirement: Requirement::Must,
    summary: "A SinglePos subtable of format 2 must have a ValueRecord for each glyph of its Coverage table.",
    quote: "Number of ValueRecords — must equal glyphCount in the Coverage table.",
    check: |font| {
        each(font, Some(SINGLE), |place, format, body| {
            mismatched(place, format, 2, body, "ValueRecords")
        })
    },
};

pub(crate) const PAIR_SETS_MATCH_COVERAGE: Rule = Rule {
    id: "gpos/pair-sets-match-coverage",
    source: section("Pair adjustment positioning format 1: adjustments for glyph pairs"),
    requirement: Requirement::Defined,
    summary: "A PairPos subtable of format 1 has a PairSet table for each glyph of its Coverage table.",
    quote: "The pairSetOffsets array contains one offset for each glyph listed in the Coverage table",
    check: |font| {
        each(font, Some(PAIR), |place, format, body| {
            mismatched(place, format, 1, body, "PairSet tables")
        })
    },
};

pub(crate) const PAIR_VALUES_SORTED: Rule = Rule {
    id: "gpos/pair-values-sorted",
    source: section("Pair adjustment positioning format 1: adjustments for glyph pairs"),
    requirement: Requirement::Defined,
    summary: "The records of a PairSet table are in order of increasing second glyph.",
    quote: "lists the records sorted by the glyph ID of the second glyph in each pair",
    check: |font| {
        each(font, Some(PAIR), |place, _, body| {
            let mut failures = Vec::new();
            for (index, glyphs) in body.pair_sets.iter().enumerate() {
                if let Some(pair) = glyphs.windows(2).find(|pair| pair[0] >= pair[1]) {
                    failures.push(format!(
                        "the PairSet table {index} of {place}: the second glyph {} comes before {}",
                        pair[0], pair[1]
                    ));
                }
            }
            failures
        })
    },
};

/// The failure of a PairPosFormat2 subtable whose count of the classes of
/// the first or the second glyph is not the number of classes of the
/// ClassDef table.
fn class_count(place: &str, body: &Body, second: bool) -> Vec<String> {
    let number = usize::from(second) + 1;
    match body.classes.get(usize::from(second)) {
        Some(&(count, Some(highest))) if u32::from(count) != u32::from(highest) + 1 => {
            vec![format!(
                "{place} has the class{number}Count {count}, and its ClassDef table has {} classes",
                u32::from(highest) + 1
            )]
        }
        _ => Vec::new(),
    }
}

pub(crate) const CLASS1_COUNT: Rule = Rule {
    id: "gpos/class1-count",
    source: section("Pair adjustment positioning format 2: class pair adjustment"),
    requirement: Requirement::Defined,
    summary: "The class1Count of a PairPos subtable of format 2 is the number of classes of its first ClassDef table, class 0 included.",
    quote: "Number of classes in classDef1 table — includes class 0.",
    check: |font| {
        each(font, Some(PAIR), |place, _, body| {
            class_count(place, body, false)
        })
    },
};

pub(crate) const CLASS2_COUNT: Rule = Rule {
    id: "gpos/class2-count",
    source: section("Pair adjustment positioning format 2: class pair adjustment"),
    requirement: Requirement::Must,
    summary: "A PairPos subtable of format 2 must have a Class2 record for each class of its second ClassDef table, class 0 included.",
    quote: "One Class2 record must be declared for each class in the classDef2 table, including class 0.",
    check: |font| {
        each(font, Some(PAIR), |place, _, body| {
            class_count(place, body, true)
        })
    },
};

pub(crate) const EXTENSION_FORMAT: Rule = Rule {
    id: "gpos/extension-format",
    source: section("Positioning extension format 1"),
    requirement: Requirement::Defined,
    summary: "The format of an extension subtable is 1.",
    quote: "This subtable type uses one format: PosExtensionFormat1.",
    check: |font| extension_format(font, b"GPOS", EXTENSION),
};

pub(crate) const EXTENSION_LOOKUP_TYPE: Rule = Rule {
    id: "gpos/extension-lookup-type",
    source: section("Positioning extension format 1"),
    requirement: Requirement::Must,
    summary: "The extensionLookupType must not be 9.",
    quote: "The extensionLookupType field must be set to any lookup type other than 9.",
    check: |font| extension_lookup_type(font, b"GPOS", EXTENSION),
};

pub(crate) const EXTENSION_TYPES_SAME: Rule = Rule {
    id: "gpos/extension-types-same",
    source: section("Positioning extension format 1"),
    requirement: Requirement::Must,
    summary: "The extension subtables of a lookup must have the same extensionLookupType.",
    quote: "If a lookup table uses extension subtables, then all of the extension subtables must have the same extensionLookupType.",
    check: |font| extension_types_same(font, b"GPOS", EXTENSION),
};
