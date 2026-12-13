//! Rules of the chapter on the common layout table formats: the script,
//! feature and lookup lists of `GSUB` and `GPOS`, and the Coverage and
//! ClassDef tables.
use std::collections::BTreeSet;

use super::gdef::Gdef;
use crate::sfnt::Sfnt;
use crate::{Checked, Document, Outcome, Requirement, Rule, Source};

pub(crate) const fn section(section: &'static str) -> Source {
    Source {
        document: Document::OpenType,
        chapter: "chapter2",
        section,
    }
}

/// A table read by offset. A read past its end leaves the rule undecided.
#[derive(Clone, Copy)]
pub(crate) struct Table<'a> {
    tag: &'static [u8; 4],
    data: &'a [u8],
}

impl<'a> Table<'a> {
    /// The table `tag`, if the font has one.
    pub fn find(font: &Sfnt<'a>, tag: &'static [u8; 4]) -> Result<Option<Self>, Outcome> {
        if !font.has(tag) {
            return Ok(None);
        }
        let data = font.need(tag, 0)?;
        Ok(Some(Table { tag, data }))
    }

    pub fn name(&self) -> String {
        self.tag.escape_ascii().to_string()
    }

    fn bytes<const N: usize>(&self, at: usize) -> Result<[u8; N], Outcome> {
        self.data
            .get(at..)
            .and_then(|rest| rest.first_chunk())
            .copied()
            .ok_or_else(|| {
                Outcome::Undecided(format!(
                    "'{}' is {} bytes, and a field of it is at offset {at}",
                    self.name(),
                    self.data.len()
                ))
            })
    }

    /// The tag at `at`.
    pub fn tag(&self, at: usize) -> Result<String, Outcome> {
        Ok(self.bytes::<4>(at)?.escape_ascii().to_string())
    }

    pub fn u16(&self, at: usize) -> Result<u16, Outcome> {
        self.bytes(at).map(u16::from_be_bytes)
    }

    pub fn u32(&self, at: usize) -> Result<u32, Outcome> {
        self.bytes(at).map(u32::from_be_bytes)
    }

    /// The offset at `at`, as a count of bytes.
    pub fn offset(&self, at: usize) -> Result<usize, Outcome> {
        self.u16(at).map(usize::from)
    }

    /// `count` values from `at`.
    pub fn u16s(&self, at: usize, count: u16) -> Result<Vec<u16>, Outcome> {
        (0..usize::from(count))
            .map(|index| self.u16(at + 2 * index))
            .collect()
    }

    /// `count` records of three values from `at`.
    fn triples(&self, at: usize, count: u16) -> Result<Vec<[u16; 3]>, Outcome> {
        (0..usize::from(count))
            .map(|index| {
                let at = at + 6 * index;
                Ok([self.u16(at)?, self.u16(at + 2)?, self.u16(at + 4)?])
            })
            .collect()
    }

    /// The format and the extensionLookupType of the extension subtable at
    /// `at`, and where the subtable it points to starts.
    pub fn extension(&self, at: usize) -> Result<((u16, u16), usize), Outcome> {
        let offset = usize::try_from(self.u32(at + 4)?).unwrap_or(usize::MAX);
        Ok((
            (self.u16(at)?, self.u16(at + 2)?),
            at.saturating_add(offset),
        ))
    }

    /// The tag and the offset of each record of the list at `at`: a count,
    /// then the records.
    pub fn tagged(&self, at: usize) -> Result<Vec<(String, usize)>, Outcome> {
        (0..usize::from(self.u16(at)?))
            .map(|index| {
                let record = at + 2 + 6 * index;
                let tag = self.bytes::<4>(record)?.escape_ascii().to_string();
                Ok((tag, self.offset(record + 4)?))
            })
            .collect()
    }
}

struct LangSys {
    place: String,
    lookup_order: u16,
    required: u16,
    features: Vec<u16>,
}

impl LangSys {
    fn read(table: &Table<'_>, at: usize, place: String) -> Result<Self, Outcome> {
        Ok(LangSys {
            place,
            lookup_order: table.u16(at)?,
            required: table.u16(at + 2)?,
            features: table.u16s(at + 6, table.u16(at + 4)?)?,
        })
    }
}

struct Script {
    tag: String,
    has_default: bool,
    /// The tags of the LangSysRecords.
    systems: Vec<String>,
}

struct Lookup {
    kind: u16,
    flag: u16,
    /// Where each subtable starts in the table.
    subtables: Vec<usize>,
    mark_filtering_set: Option<u16>,
}

const USE_MARK_FILTERING_SET: u16 = 0x0010;

/// The lists of a `GSUB` or `GPOS` table.
struct Layout {
    name: String,
    scripts: Vec<Script>,
    /// The LangSys tables of every script.
    systems: Vec<LangSys>,
    /// The tag and the lookupListIndices of each feature.
    features: Vec<(String, Vec<u16>)>,
    lookups: Vec<Lookup>,
}

impl Layout {
    fn read(table: &Table<'_>) -> Result<Self, Outcome> {
        let name = table.name();
        let mut layout = Layout {
            name: name.clone(),
            scripts: Vec::new(),
            systems: Vec::new(),
            features: Vec::new(),
            lookups: Vec::new(),
        };
        let lists = [table.offset(4)?, table.offset(6)?, table.offset(8)?];
        let [script_list, feature_list, lookup_list] = lists;
        let scripts = match script_list {
            0 => Vec::new(),
            list => table.tagged(list)?,
        };
        for (tag, offset) in scripts {
            let script = script_list + offset;
            let default = table.offset(script)?;
            if default != 0 {
                let place = format!("the default language system of the {name} script '{tag}'");
                let system = LangSys::read(table, script + default, place)?;
                layout.systems.push(system);
            }
            let mut systems = Vec::new();
            for (system, offset) in table.tagged(script + 2)? {
                let place = format!("the language system '{system}' of the {name} script '{tag}'");
                let read = LangSys::read(table, script + offset, place)?;
                layout.systems.push(read);
                systems.push(system);
            }
            layout.scripts.push(Script {
                tag,
                has_default: default != 0,
                systems,
            });
        }
        let features = match feature_list {
            0 => Vec::new(),
            list => table.tagged(list)?,
        };
        for (tag, offset) in features {
            let feature = feature_list + offset;
            let lookups = table.u16s(feature + 4, table.u16(feature + 2)?)?;
            layout.features.push((tag, lookups));
        }
        if lookup_list != 0 {
            for offset in table.u16s(lookup_list + 2, table.u16(lookup_list)?)? {
                let lookup = lookup_list + usize::from(offset);
                let flag = table.u16(lookup + 2)?;
                let subtables = table.u16s(lookup + 6, table.u16(lookup + 4)?)?;
                let mark_filtering_set = if flag & USE_MARK_FILTERING_SET == 0 {
                    None
                } else {
                    Some(table.u16(lookup + 6 + 2 * subtables.len())?)
                };
                layout.lookups.push(Lookup {
                    kind: table.u16(lookup)?,
                    flag,
                    subtables: subtables
                        .into_iter()
                        .map(|offset| lookup + usize::from(offset))
                        .collect(),
                    mark_filtering_set,
                });
            }
        }
        Ok(layout)
    }
}

/// A subtable of a lookup. For a lookup of the extension type, it is the
/// subtable an extension subtable points to.
pub(crate) struct Subtable {
    pub place: String,
    pub kind: u16,
    /// Where the subtable starts in the table.
    pub at: usize,
}

/// A lookup, with its extension subtables followed.
pub(crate) struct Resolved {
    pub index: usize,
    pub kind: u16,
    /// The format and the extensionLookupType of each extension subtable.
    pub extensions: Vec<(u16, u16)>,
    /// The subtables, but for what extension subtables of a format other
    /// than 1 point to.
    pub subtables: Vec<Subtable>,
}

/// The lookups of `table`, whose extension subtables are of the lookup
/// type `extension`.
pub(crate) fn resolved(table: &Table<'_>, extension: u16) -> Result<Vec<Resolved>, Outcome> {
    let layout = Layout::read(table)?;
    let mut lookups = Vec::new();
    for (index, lookup) in layout.lookups.iter().enumerate() {
        let mut read = Resolved {
            index,
            kind: lookup.kind,
            extensions: Vec::new(),
            subtables: Vec::new(),
        };
        for (number, &at) in lookup.subtables.iter().enumerate() {
            let (kind, at) = if lookup.kind == extension {
                let (found, target) = table.extension(at)?;
                read.extensions.push(found);
                if found.0 != 1 {
                    continue;
                }
                (found.1, target)
            } else {
                (lookup.kind, at)
            };
            let place = format!("subtable {number} of the {} lookup {index}", layout.name);
            read.subtables.push(Subtable { place, kind, at });
        }
        lookups.push(read);
    }
    Ok(lookups)
}

/// The lookups of the table `tag` that are of its `extension` type.
fn extensions(
    font: &Sfnt<'_>,
    tag: &'static [u8; 4],
    extension: u16,
) -> Result<Vec<Resolved>, Outcome> {
    let name = tag.escape_ascii();
    let Some(table) = Table::find(font, tag)? else {
        return Err(Outcome::NotApplicable(format!(
            "the font has no '{name}' table"
        )));
    };
    let mut lookups = resolved(&table, extension)?;
    lookups.retain(|lookup| lookup.kind == extension);
    if lookups.is_empty() {
        return Err(Outcome::NotApplicable(format!(
            "'{name}' has no lookup of the type {extension}"
        )));
    }
    Ok(lookups)
}

/// The extension subtables of the table `tag` whose format is not 1.
pub(crate) fn extension_format(font: &Sfnt<'_>, tag: &'static [u8; 4], extension: u16) -> Checked {
    let mut failures = Vec::new();
    for lookup in extensions(font, tag, extension)? {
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
}

/// The lookups of the table `tag` with an extension subtable that points
/// to another extension subtable.
pub(crate) fn extension_lookup_type(
    font: &Sfnt<'_>,
    tag: &'static [u8; 4],
    extension: u16,
) -> Checked {
    Ok(extensions(font, tag, extension)?
        .iter()
        .filter(|lookup| lookup.extensions.iter().any(|found| found.1 == extension))
        .map(|lookup| {
            format!(
                "the lookup {} has an extension subtable of the type {extension}",
                lookup.index
            )
        })
        .collect())
}

/// The lookups of the table `tag` whose extension subtables differ in
/// their extensionLookupType.
pub(crate) fn extension_types_same(
    font: &Sfnt<'_>,
    tag: &'static [u8; 4],
    extension: u16,
) -> Checked {
    let mut failures = Vec::new();
    for lookup in extensions(font, tag, extension)? {
        let mut kinds: Vec<u16> = lookup.extensions.iter().map(|found| found.1).collect();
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
}

/// What `report` says of the `GSUB` and the `GPOS` table.
fn each(font: &Sfnt<'_>, report: fn(&Layout) -> Vec<String>) -> Checked {
    let mut failures = Vec::new();
    let mut found = false;
    for tag in [b"GSUB", b"GPOS"] {
        if let Some(table) = Table::find(font, tag)? {
            found = true;
            failures.extend(report(&Layout::read(&table)?));
        }
    }
    if found {
        Ok(failures)
    } else {
        Err(Outcome::NotApplicable(
            "the font has neither a 'GSUB' nor a 'GPOS' table".to_owned(),
        ))
    }
}

/// The tags of the scripts, then those of the features, of the `GSUB` and
/// the `GPOS` table, if the font has either.
pub(crate) fn tags(font: &Sfnt<'_>) -> Result<Option<[BTreeSet<String>; 2]>, Outcome> {
    let mut tags = [BTreeSet::new(), BTreeSet::new()];
    let mut found = false;
    for tag in [b"GSUB", b"GPOS"] {
        if let Some(table) = Table::find(font, tag)? {
            found = true;
            let layout = Layout::read(&table)?;
            tags[0].extend(layout.scripts.into_iter().map(|script| script.tag));
            tags[1].extend(layout.features.into_iter().map(|feature| feature.0));
        }
    }
    Ok(found.then_some(tags))
}

/// The adjacent pairs of `tags` that are out of alphabetical order. Two
/// equal tags are out of order when `strict`.
pub(crate) fn unsorted(tags: &[&str], strict: bool) -> impl Iterator<Item = (String, String)> {
    tags.windows(2)
        .filter(move |pair| pair[0] > pair[1] || (strict && pair[0] == pair[1]))
        .map(|pair| (pair[0].to_owned(), pair[1].to_owned()))
}

pub(crate) const SCRIPT_RECORDS_SORTED: Rule = Rule {
    id: "layout/script-records-sorted",
    source: section("ScriptList table"),
    requirement: Requirement::Defined,
    summary: "The ScriptRecords are in alphabetical order of their tags.",
    quote: "Array of ScriptRecords, listed alphabetically by script tag",
    check: |font| {
        each(font, |layout| {
            let tags: Vec<&str> = layout.scripts.iter().map(|s| s.tag.as_str()).collect();
            unsorted(&tags, true)
                .map(|(first, second)| {
                    format!(
                        "{}: the script '{first}' comes before '{second}'",
                        layout.name
                    )
                })
                .collect()
        })
    },
};

pub(crate) const DFLT_DEFAULT_LANG_SYS: Rule = Rule {
    id: "layout/dflt-default-lang-sys",
    source: section("ScriptList table"),
    requirement: Requirement::Must,
    summary: "A DFLT script table must have a default language system table.",
    quote: "If there is a DFLT script table, it must have a default language system table",
    check: |font| {
        each(font, |layout| {
            layout
                .scripts
                .iter()
                .filter(|script| script.tag == "DFLT" && !script.has_default)
                .map(|_| {
                    format!(
                        "the {} script 'DFLT' has no default language system",
                        layout.name
                    )
                })
                .collect()
        })
    },
};

pub(crate) const LANG_SYS_RECORDS_SORTED: Rule = Rule {
    id: "layout/lang-sys-records-sorted",
    source: section("Script table"),
    requirement: Requirement::Must,
    summary: "The LangSysRecords of a script must be in alphabetical order of their tags.",
    quote: "The LangSysRecord array must be sorted alphabetically by language system tag.",
    check: |font| {
        each(font, |layout| {
            let mut failures = Vec::new();
            for script in &layout.scripts {
                let tags: Vec<&str> = script.systems.iter().map(String::as_str).collect();
                failures.extend(unsorted(&tags, true).map(|(first, second)| {
                    format!(
                        "the {} script '{}': the language system '{first}' comes before '{second}'",
                        layout.name, script.tag
                    )
                }));
            }
            failures
        })
    },
};

pub(crate) const LOOKUP_ORDER_RESERVED: Rule = Rule {
    id: "layout/lookup-order-reserved",
    source: section("Language system table"),
    requirement: Requirement::Defined,
    summary: "The lookupOrderOffset of a LangSys table is reserved and set to NULL.",
    quote: "Reserved—set to NULL.",
    check: |font| {
        each(font, |layout| {
            layout
                .systems
                .iter()
                .filter(|system| system.lookup_order != 0)
                .map(|system| {
                    format!(
                        "{} has the lookupOrderOffset {}",
                        system.place, system.lookup_order
                    )
                })
                .collect()
        })
    },
};

pub(crate) const REQUIRED_FEATURE_INDEX: Rule = Rule {
    id: "layout/required-feature-index",
    source: section("Language system table"),
    requirement: Requirement::Defined,
    summary: "The requiredFeatureIndex is the index of a feature, or 0xFFFF.",
    quote: "Index of a feature required for this language system;",
    check: |font| {
        each(font, |layout| {
            layout
                .systems
                .iter()
                .filter(|system| {
                    system.required != 0xFFFF
                        && usize::from(system.required) >= layout.features.len()
                })
                .map(|system| {
                    format!(
                        "{} requires the feature {}, and {} has {} features",
                        system.place,
                        system.required,
                        layout.name,
                        layout.features.len()
                    )
                })
                .collect()
        })
    },
};

pub(crate) const FEATURE_INDICES: Rule = Rule {
    id: "layout/feature-indices",
    source: section("Language system table"),
    requirement: Requirement::Defined,
    summary: "Each of the featureIndices is the index of a feature.",
    quote: "Array of indices into the FeatureList, in arbitrary order.",
    check: |font| {
        each(font, |layout| {
            let mut failures = Vec::new();
            for system in &layout.systems {
                for &index in &system.features {
                    if usize::from(index) >= layout.features.len() {
                        failures.push(format!(
                            "{} lists the feature {index}, and {} has {} features",
                            system.place,
                            layout.name,
                            layout.features.len()
                        ));
                    }
                }
            }
            failures
        })
    },
};

pub(crate) const FEATURE_RECORDS_SORTED: Rule = Rule {
    id: "layout/feature-records-sorted",
    source: section("FeatureList table"),
    requirement: Requirement::Should,
    summary: "The FeatureRecords should be in alphabetical order of their tags.",
    quote: "The FeatureRecord array should be sorted alphabetically by feature tag.",
    check: |font| {
        each(font, |layout| {
            let tags: Vec<&str> = layout.features.iter().map(|f| f.0.as_str()).collect();
            unsorted(&tags, false)
                .map(|(first, second)| {
                    format!(
                        "{}: the feature '{first}' comes before '{second}'",
                        layout.name
                    )
                })
                .collect()
        })
    },
};

pub(crate) const LOOKUP_LIST_INDICES: Rule = Rule {
    id: "layout/lookup-list-indices",
    source: section("Feature table"),
    requirement: Requirement::Defined,
    summary: "Each of the lookupListIndices of a feature is the index of a lookup.",
    quote: "Array of indices into the LookupList — zero-based.",
    check: |font| {
        each(font, |layout| {
            let mut failures = Vec::new();
            for (index, (tag, lookups)) in layout.features.iter().enumerate() {
                for &lookup in lookups {
                    if usize::from(lookup) >= layout.lookups.len() {
                        failures.push(format!(
                            "the {} feature {index} ('{tag}') lists the lookup {lookup} of {}",
                            layout.name,
                            layout.lookups.len()
                        ));
                    }
                }
            }
            failures
        })
    },
};

/// The lookups whose lookupFlag has a bit of `mask`.
fn flagged(layout: &Layout, mask: u16) -> Vec<String> {
    layout
        .lookups
        .iter()
        .enumerate()
        .filter(|(_, lookup)| lookup.flag & mask != 0)
        .map(|(index, lookup)| {
            format!(
                "the {} lookup {index} has the flag 0x{:04X}",
                layout.name, lookup.flag
            )
        })
        .collect()
}

pub(crate) const LOOKUP_FLAG_RESERVED: Rule = Rule {
    id: "layout/lookup-flag-reserved",
    source: section("Lookup table"),
    requirement: Requirement::Defined,
    summary: "Bits 5 to 7 of a lookupFlag are reserved and set to 0.",
    quote: "For future use (Set to zero)",
    check: |font| each(font, |layout| flagged(layout, 0x00E0)),
};

/// The lookups with a bit of `mask`, when `present` says the `GDEF` table
/// lacks what those bits need.
fn needs(
    font: &Sfnt<'_>,
    mask: fn(&Layout) -> Vec<String>,
    present: fn(&Gdef<'_>) -> bool,
) -> Checked {
    let flagged = each(font, mask)?;
    if flagged.is_empty() || Gdef::find(font)?.is_some_and(|gdef| present(&gdef)) {
        return Ok(Vec::new());
    }
    Ok(flagged)
}

pub(crate) const IGNORE_FLAGS_NEED_GLYPH_CLASSES: Rule = Rule {
    id: "layout/ignore-flags-need-glyph-classes",
    source: section("Lookup table"),
    requirement: Requirement::Must,
    summary: "A lookup that ignores base glyphs, ligatures or marks must come with a GlyphClassDef table.",
    quote: "If any of these flags are set, a Glyph Class Definition table must be present.",
    check: |font| {
        needs(
            font,
            |layout| flagged(layout, 0x000E),
            |gdef| gdef.glyph_classes != 0,
        )
    },
};

pub(crate) const MARK_ATTACHMENT_FILTER_NEEDS_CLASSES: Rule = Rule {
    id: "layout/mark-attachment-filter-needs-classes",
    source: section("Lookup table"),
    requirement: Requirement::Must,
    summary: "A lookup with a mark attachment class filter must come with a MarkAttachClassDef table.",
    quote: "If MARK_ATTACHMENT_CLASS_FILTER is non-zero, then mark attachment classes must be defined in the Mark Attachment Class Definition table in the GDEF table.",
    check: |font| {
        needs(
            font,
            |layout| flagged(layout, 0xFF00),
            |gdef| gdef.mark_classes != 0,
        )
    },
};

pub(crate) const MARK_FILTERING_SET_NEEDS_MARK_GLYPH_SETS: Rule = Rule {
    id: "layout/mark-filtering-set-needs-mark-glyph-sets",
    source: section("Lookup table"),
    requirement: Requirement::Must,
    summary: "A lookup with a mark filtering set must come with a MarkGlyphSets table.",
    quote: "a MarkGlyphSets table must be present in GDEF table",
    check: |font| {
        needs(
            font,
            |layout| flagged(layout, USE_MARK_FILTERING_SET),
            |gdef| gdef.mark_sets != 0,
        )
    },
};

pub(crate) const MARK_FILTERING_SET_INDEX: Rule = Rule {
    id: "layout/mark-filtering-set-index",
    source: section("Lookup table"),
    requirement: Requirement::Defined,
    summary: "The markFilteringSet of a lookup is the index of a mark glyph set.",
    quote: "Index (base 0) into GDEF mark glyph sets structure.",
    check: |font| {
        let sets = match Gdef::find(font)? {
            Some(gdef) => gdef.mark_set_count()?,
            None => None,
        };
        let Some(sets) = sets else {
            return Err(Outcome::NotApplicable(
                "the font has no MarkGlyphSets table of format 1".to_owned(),
            ));
        };
        let mut failures = Vec::new();
        for tag in [b"GSUB", b"GPOS"] {
            let Some(table) = Table::find(font, tag)? else {
                continue;
            };
            let layout = Layout::read(&table)?;
            for (index, lookup) in layout.lookups.iter().enumerate() {
                if let Some(set) = lookup.mark_filtering_set.filter(|&set| set >= sets) {
                    failures.push(format!(
                        "the {} lookup {index} filters by the mark glyph set {set} of {sets}",
                        layout.name
                    ));
                }
            }
        }
        Ok(failures)
    },
};

/// A Coverage table.
pub(crate) enum Coverage {
    Glyphs(Vec<u16>),
    /// startGlyphID, endGlyphID and startCoverageIndex of each range.
    Ranges(Vec<[u16; 3]>),
    Unknown(u16),
}

impl Coverage {
    pub fn read(table: &Table<'_>, at: usize) -> Result<Self, Outcome> {
        let count = table.u16(at + 2);
        Ok(match table.u16(at)? {
            1 => Self::Glyphs(table.u16s(at + 4, count?)?),
            2 => Self::Ranges(table.triples(at + 4, count?)?),
            format => Self::Unknown(format),
        })
    }

    /// How many glyphs the table covers, when its format is known.
    pub fn len(&self) -> Option<usize> {
        match self {
            Self::Glyphs(glyphs) => Some(glyphs.len()),
            Self::Ranges(ranges) => Some(
                ranges
                    .iter()
                    .map(|range| usize::from(range[1].saturating_sub(range[0])) + 1)
                    .sum(),
            ),
            Self::Unknown(_) => None,
        }
    }
}

/// A ClassDef table.
pub(crate) enum ClassDef {
    /// The class of each glyph from a first one on.
    Array(Vec<u16>),
    /// startGlyphID, endGlyphID and class of each range.
    Ranges(Vec<[u16; 3]>),
    Unknown(u16),
}

impl ClassDef {
    pub fn read(table: &Table<'_>, at: usize) -> Result<Self, Outcome> {
        Ok(match table.u16(at)? {
            1 => Self::Array(table.u16s(at + 6, table.u16(at + 4)?)?),
            2 => Self::Ranges(table.triples(at + 4, table.u16(at + 2)?)?),
            format => Self::Unknown(format),
        })
    }

    /// The highest class the table assigns, when its format is known.
    pub fn highest(&self) -> Option<u16> {
        match self {
            Self::Array(classes) => Some(classes.iter().copied().max().unwrap_or(0)),
            Self::Ranges(ranges) => Some(ranges.iter().map(|range| range[2]).max().unwrap_or(0)),
            Self::Unknown(_) => None,
        }
    }
}

/// The ranges of each table of format 2, each with where the table is.
type Ranges = Vec<(String, Vec<[u16; 3]>)>;

/// Tables of one kind, each with where it is.
type Placed<T> = Vec<(String, T)>;

/// The Coverage and the ClassDef tables the rules reach, each with where
/// it is: those of the `GDEF` table, of the subtables that
/// [`super::gsub`] and [`super::gpos`] read, and of the contextual
/// subtables of `GSUB` and `GPOS`.
fn shared(font: &Sfnt<'_>) -> Result<(Placed<Coverage>, Placed<ClassDef>), Outcome> {
    let gdef = Gdef::find(font)?;
    let contexts = super::context::find(font)?;
    if gdef.is_none() && contexts.is_none() {
        return Err(Outcome::NotApplicable(
            "the font has no 'GDEF', 'GSUB' or 'GPOS' table".to_owned(),
        ));
    }
    let (mut coverages, mut class_defs) = match gdef {
        Some(gdef) => (gdef.coverages()?, gdef.class_defs()?),
        None => (Vec::new(), Vec::new()),
    };
    coverages.extend(super::gsub::coverages(font)?.into_iter().flatten());
    for (place, body) in super::gpos::bodies(font)?.into_iter().flatten() {
        coverages.push((format!("the Coverage table of {place}"), body.coverage));
        for (index, class_def) in body.class_defs.into_iter().enumerate() {
            class_defs.push((format!("the ClassDef table {index} of {place}"), class_def));
        }
    }
    coverages.extend(super::attach::coverages(font)?.into_iter().flatten());
    for context in contexts.into_iter().flatten() {
        let place = context.place;
        for (index, coverage) in context.coverages.into_iter().enumerate() {
            coverages.push((format!("the Coverage table {index} of {place}"), coverage));
        }
        for (index, class_def) in context.class_defs.into_iter().enumerate() {
            class_defs.push((format!("the ClassDef table {index} of {place}"), class_def));
        }
    }
    Ok((coverages, class_defs))
}

fn coverages(font: &Sfnt<'_>) -> Result<Vec<(String, Coverage)>, Outcome> {
    Ok(shared(font)?.0)
}

/// The ranges of each Coverage table of format 2.
fn coverage_ranges(font: &Sfnt<'_>) -> Result<Ranges, Outcome> {
    Ok(coverages(font)?
        .into_iter()
        .filter_map(|(place, coverage)| match coverage {
            Coverage::Ranges(ranges) => Some((place, ranges)),
            _ => None,
        })
        .collect())
}

/// The ranges of each ClassDef table of format 2.
fn class_ranges(font: &Sfnt<'_>) -> Result<Ranges, Outcome> {
    Ok(shared(font)?
        .1
        .into_iter()
        .filter_map(|(place, class_def)| match class_def {
            ClassDef::Ranges(ranges) => Some((place, ranges)),
            _ => None,
        })
        .collect())
}

/// What `report` says of each adjacent pair of ranges.
fn adjacent(tables: &Ranges, report: fn(&[u16; 3], &[u16; 3]) -> Option<String>) -> Vec<String> {
    let mut failures = Vec::new();
    for (place, ranges) in tables {
        for pair in ranges.windows(2) {
            if let Some(failure) = report(&pair[0], &pair[1]) {
                failures.push(format!("{place}: {failure}"));
            }
        }
    }
    failures
}

pub(crate) const COVERAGE_FORMAT: Rule = Rule {
    id: "layout/coverage-format",
    source: section("Coverage table"),
    requirement: Requirement::Defined,
    summary: "The format of a Coverage table is 1 or 2.",
    quote: "In a Coverage table, a format field specifies the format as an integer: 1 = lists, and 2 = ranges.",
    check: |font| {
        Ok(coverages(font)?
            .iter()
            .filter_map(|(place, coverage)| match coverage {
                Coverage::Unknown(format) => Some(format!("{place} has the format {format}")),
                _ => None,
            })
            .collect())
    },
};

pub(crate) const COVERAGE_GLYPHS_SORTED: Rule = Rule {
    id: "layout/coverage-glyphs-sorted",
    source: section("Coverage format 1"),
    requirement: Requirement::Must,
    summary: "The glyph IDs of a Coverage table of format 1 must increase.",
    quote: "The glyph indices must be in numerical order for binary searching of the list.",
    check: |font| {
        let mut failures = Vec::new();
        for (place, coverage) in coverages(font)? {
            let Coverage::Glyphs(glyphs) = coverage else {
                continue;
            };
            for pair in glyphs.windows(2).filter(|pair| pair[0] >= pair[1]) {
                failures.push(format!(
                    "{place}: the glyph {} comes before {}",
                    pair[0], pair[1]
                ));
            }
        }
        Ok(failures)
    },
};

pub(crate) const COVERAGE_RANGES_SORTED: Rule = Rule {
    id: "layout/coverage-ranges-sorted",
    source: section("Coverage format 2"),
    requirement: Requirement::Must,
    summary: "The ranges of a Coverage table of format 2 must be in order of their first glyph, and must not overlap.",
    quote: "Ranges must be in startGlyphID order, and they must be distinct, with no overlapping.",
    check: |font| {
        Ok(adjacent(&coverage_ranges(font)?, |first, second| {
            (second[0] <= first[1]).then(|| {
                format!(
                    "the range {} to {} comes before the range {} to {}",
                    first[0], first[1], second[0], second[1]
                )
            })
        }))
    },
};

pub(crate) const COVERAGE_START_INDEX: Rule = Rule {
    id: "layout/coverage-start-index",
    source: section("Coverage format 2"),
    requirement: Requirement::Must,
    summary: "The startCoverageIndex of a range must be the number of glyphs in the ranges before it.",
    quote: "startCoverageIndex for each non-initial range must equal the length of the preceding range (endGlyphID - startGlyphID + 1) added to the startCoverageIndex of the preceding range.",
    check: |font| {
        let tables = coverage_ranges(font)?;
        let mut failures: Vec<String> = tables
            .iter()
            .filter_map(|(place, ranges)| {
                let first = ranges.first().filter(|first| first[2] != 0)?;
                Some(format!(
                    "{place}: the first range has the startCoverageIndex {}",
                    first[2]
                ))
            })
            .collect();
        failures.extend(adjacent(&tables, |first, second| {
            let expected = u32::from(first[2]) + u32::from(first[1].saturating_sub(first[0])) + 1;
            (u32::from(second[2]) != expected).then(|| {
                format!(
                    "the range from {} has the startCoverageIndex {}, not {expected}",
                    second[0], second[2]
                )
            })
        }));
        Ok(failures)
    },
};

pub(crate) const CLASS_DEF_FORMAT: Rule = Rule {
    id: "layout/class-def-format",
    source: section("Class definition table"),
    requirement: Requirement::Defined,
    summary: "The format of a ClassDef table is 1 or 2.",
    quote: "The ClassDef table can have either of two formats",
    check: |font| {
        Ok(shared(font)?
            .1
            .iter()
            .filter_map(|(place, class_def)| match class_def {
                ClassDef::Unknown(format) => Some(format!("{place} has the format {format}")),
                _ => None,
            })
            .collect())
    },
};

pub(crate) const CLASS_RANGES_SORTED: Rule = Rule {
    id: "layout/class-ranges-sorted",
    source: section("Class definition format 2"),
    requirement: Requirement::Must,
    summary: "The ranges of a ClassDef table of format 2 must be in order of their first glyph.",
    quote: "The records must be sorted by the first glyph ID in each range.",
    check: |font| {
        Ok(adjacent(&class_ranges(font)?, |first, second| {
            (second[0] < first[0]).then(|| {
                format!(
                    "the range from {} comes before the range from {}",
                    first[0], second[0]
                )
            })
        }))
    },
};

pub(crate) const CLASS_RANGES_DISTINCT: Rule = Rule {
    id: "layout/class-ranges-distinct",
    source: section("Class definition format 2"),
    requirement: Requirement::Must,
    summary: "The ranges of a ClassDef table of format 2 must not overlap.",
    quote: "The glyph ranges must not overlap.",
    check: |font| {
        Ok(adjacent(&class_ranges(font)?, |first, second| {
            (first[0] <= second[1] && second[0] <= first[1]).then(|| {
                format!(
                    "the range {} to {} overlaps the range {} to {}",
                    first[0], first[1], second[0], second[1]
                )
            })
        }))
    },
};
