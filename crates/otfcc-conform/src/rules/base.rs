//! Rules of the `BASE` chapter.
use super::layout::{Table, tags, unsorted};
use crate::sfnt::{Sfnt, u16_at};
use crate::{Checked, Document, Outcome, Requirement, Rule, Source};

const fn section(section: &'static str) -> Source {
    Source {
        document: Document::OpenType,
        chapter: "base",
        section,
    }
}

struct Coord {
    place: String,
    format: u16,
    /// The referenceGlyph of a BaseCoord table of the format 2.
    glyph: Option<u16>,
}

struct Values {
    default: u16,
    /// How many offsets to BaseCoord tables the table has, and how many of
    /// them are NULL.
    coords: usize,
    null: usize,
}

struct MinMax {
    place: String,
    /// The tags of the FeatMinMax records.
    features: Vec<String>,
}

struct Script {
    place: String,
    values: Option<Values>,
    /// The tags of the BaseLangSys records.
    systems: Vec<String>,
    min_maxes: Vec<MinMax>,
}

struct Axis {
    name: &'static str,
    /// The baseline tags, if the Axis table has a BaseTagList table.
    baselines: Option<Vec<String>>,
    /// The tag of each BaseScriptRecord, and whether its offset is NULL.
    records: Vec<(String, bool)>,
    scripts: Vec<Script>,
    coords: Vec<Coord>,
    /// Where each Device or VariationIndex table of the BaseCoord tables
    /// starts in the table.
    devices: Vec<usize>,
}

impl Axis {
    /// Reads the BaseCoord table at `offset` from `base`, unless the
    /// offset is NULL.
    fn coord(
        &mut self,
        table: &Table<'_>,
        base: usize,
        offset: usize,
        place: &str,
    ) -> Result<(), Outcome> {
        if offset == 0 {
            return Ok(());
        }
        let at = base + offset;
        let format = table.u16(at)?;
        if format == 3 {
            let device = table.offset(at + 4)?;
            if device != 0 {
                self.devices.push(at + device);
            }
        }
        self.coords.push(Coord {
            place: format!("a BaseCoord table of {place}"),
            format,
            glyph: if format == 2 {
                Some(table.u16(at + 4)?)
            } else {
                None
            },
        });
        Ok(())
    }

    fn min_max(&mut self, table: &Table<'_>, at: usize, place: String) -> Result<MinMax, Outcome> {
        for field in [at, at + 2] {
            self.coord(table, at, table.offset(field)?, &place)?;
        }
        let mut features = Vec::new();
        for index in 0..usize::from(table.u16(at + 4)?) {
            let record = at + 6 + 8 * index;
            features.push(table.tag(record)?);
            for field in [record + 4, record + 6] {
                self.coord(table, at, table.offset(field)?, &place)?;
            }
        }
        Ok(MinMax { place, features })
    }

    fn script(&mut self, table: &Table<'_>, at: usize, place: String) -> Result<(), Outcome> {
        let mut script = Script {
            place: place.clone(),
            values: None,
            systems: Vec::new(),
            min_maxes: Vec::new(),
        };
        let values = table.offset(at)?;
        if values != 0 {
            let values = at + values;
            let offsets = table.u16s(values + 4, table.u16(values + 2)?)?;
            for &offset in &offsets {
                self.coord(table, values, usize::from(offset), &place)?;
            }
            script.values = Some(Values {
                default: table.u16(values)?,
                coords: offsets.len(),
                null: offsets.iter().filter(|&&offset| offset == 0).count(),
            });
        }
        let default = table.offset(at + 2)?;
        if default != 0 {
            let place = format!("the default MinMax table of {place}");
            let min_max = self.min_max(table, at + default, place)?;
            script.min_maxes.push(min_max);
        }
        for (system, offset) in table.tagged(at + 4)? {
            if offset != 0 {
                let place =
                    format!("the MinMax table of the language system '{system}' of {place}");
                let min_max = self.min_max(table, at + offset, place)?;
                script.min_maxes.push(min_max);
            }
            script.systems.push(system);
        }
        self.scripts.push(script);
        Ok(())
    }

    fn read(table: &Table<'_>, at: usize, name: &'static str) -> Result<Self, Outcome> {
        let mut axis = Axis {
            name,
            baselines: None,
            records: Vec::new(),
            scripts: Vec::new(),
            coords: Vec::new(),
            devices: Vec::new(),
        };
        let baselines = table.offset(at)?;
        if baselines != 0 {
            let list = at + baselines;
            let tags = (0..usize::from(table.u16(list)?))
                .map(|index| table.tag(list + 2 + 4 * index))
                .collect::<Result<_, _>>()?;
            axis.baselines = Some(tags);
        }
        let list = table.offset(at + 2)?;
        if list == 0 {
            return Ok(axis);
        }
        for (tag, offset) in table.tagged(at + list)? {
            if offset != 0 {
                let place = format!("the script '{tag}' of the {name} axis");
                axis.script(table, at + list + offset, place)?;
            }
            axis.records.push((tag, offset == 0));
        }
        Ok(axis)
    }
}

/// The Axis tables of the `BASE` table.
fn axes(font: &Sfnt<'_>) -> Result<Vec<Axis>, Outcome> {
    let Some(table) = Table::find(font, b"BASE")? else {
        return Err(Outcome::NotApplicable(
            "the font has no 'BASE' table".to_owned(),
        ));
    };
    let mut axes = Vec::new();
    for (field, name) in [(4, "horizontal"), (6, "vertical")] {
        let offset = table.offset(field)?;
        if offset != 0 {
            axes.push(Axis::read(&table, offset, name)?);
        }
    }
    Ok(axes)
}

/// Where each Device or VariationIndex table of the BaseCoord tables
/// starts in the `BASE` table, if the font has one.
pub(crate) fn devices(font: &Sfnt<'_>) -> Result<Vec<usize>, Outcome> {
    if !font.has(b"BASE") {
        return Ok(Vec::new());
    }
    Ok(axes(font)?
        .into_iter()
        .flat_map(|axis| axis.devices)
        .collect())
}

/// What `report` says of each Axis table.
fn each(font: &Sfnt<'_>, report: fn(&Axis) -> Vec<String>) -> Checked {
    Ok(axes(font)?.iter().flat_map(report).collect())
}

/// The failures of the lists of tags that are out of alphabetical order:
/// each is `(place, tags)`, and `what` names a tag.
fn out_of_order<'a>(
    lists: impl Iterator<Item = (String, &'a [String])>,
    what: &str,
) -> Vec<String> {
    let mut failures = Vec::new();
    for (place, tags) in lists {
        let tags: Vec<&str> = tags.iter().map(String::as_str).collect();
        failures.extend(unsorted(&tags, true).map(|(first, second)| {
            format!("{place}: the {what} '{first}' comes before '{second}'")
        }));
    }
    failures
}

/// The failures of the tags of `listed` that are not in the script tags or
/// the feature tags, by `index`, of the `GSUB` and the `GPOS` table.
fn unknown_tags(
    font: &Sfnt<'_>,
    index: usize,
    what: &str,
    listed: fn(&Axis) -> Vec<(String, String)>,
) -> Checked {
    let axes = axes(font)?;
    let Some(tags) = tags(font)? else {
        return Err(Outcome::NotApplicable(
            "the font has neither a 'GSUB' nor a 'GPOS' table".to_owned(),
        ));
    };
    Ok(axes
        .iter()
        .flat_map(listed)
        .filter(|(_, tag)| !tags[index].contains(tag))
        .map(|(place, tag)| format!("{place}: no {what} of 'GSUB' or 'GPOS' has the tag '{tag}'"))
        .collect())
}

pub(crate) const VERSION: Rule = Rule {
    id: "base/version",
    source: section("BASE Header"),
    requirement: Requirement::Defined,
    summary: "The version is 1.0 or 1.1.",
    quote: "Two versions are defined.",
    check: |font| {
        if !font.has(b"BASE") {
            return Err(Outcome::NotApplicable(
                "the font has no 'BASE' table".to_owned(),
            ));
        }
        let base = font.need(b"BASE", 4)?;
        let (major, minor) = (u16_at(base, 0), u16_at(base, 2));
        Ok(if major == 1 && minor <= 1 {
            Vec::new()
        } else {
            vec![format!("the version is {major}.{minor}")]
        })
    },
};

pub(crate) const BASELINE_TAGS_SORTED: Rule = Rule {
    id: "base/baseline-tags-sorted",
    source: section("BaseTagList table"),
    requirement: Requirement::Must,
    summary: "The baseline tags of a BaseTagList table must be in alphabetical order.",
    quote: "Array of 4-byte baseline identification tags — must be in alphabetical order.",
    check: |font| {
        each(font, |axis| {
            let place = format!("the BaseTagList table of the {} axis", axis.name);
            let lists = axis.baselines.iter().map(|tags| (place.clone(), &tags[..]));
            out_of_order(lists, "baseline tag")
        })
    },
};

pub(crate) const SCRIPT_RECORDS_SORTED: Rule = Rule {
    id: "base/script-records-sorted",
    source: section("BaseScriptList table"),
    requirement: Requirement::Defined,
    summary: "The BaseScriptRecords are in alphabetical order of their tags.",
    quote: "BaseScriptRecords are stored in the baseScriptRecords array, ordered alphabetically by the baseScriptTag in each record.",
    check: |font| {
        each(font, |axis| {
            let tags: Vec<String> = axis.records.iter().map(|record| record.0.clone()).collect();
            let place = format!("the BaseScriptList table of the {} axis", axis.name);
            out_of_order(std::iter::once((place, &tags[..])), "script")
        })
    },
};

pub(crate) const SCRIPT_OFFSET: Rule = Rule {
    id: "base/script-offset",
    source: section("BaseScriptList table"),
    requirement: Requirement::Must,
    summary: "A BaseScriptRecord must have an offset to a BaseScript table.",
    quote: "Each record also must include an offset to a BaseScript table that defines the baseline and min/max extent data for the script.",
    check: |font| {
        each(font, |axis| {
            axis.records
                .iter()
                .filter(|record| record.1)
                .map(|(tag, _)| {
                    format!(
                        "the BaseScriptRecord '{tag}' of the {} axis has a NULL offset",
                        axis.name
                    )
                })
                .collect()
        })
    },
};

pub(crate) const SCRIPT_TAG: Rule = Rule {
    id: "base/script-tag",
    source: section("BaseScriptList table"),
    requirement: Requirement::Must,
    summary: "The tag of a BaseScriptRecord must be a script tag of the GSUB or the GPOS table.",
    quote: "A BaseScriptRecord contains a script identification tag (baseScriptTag), which must be identical to the ScriptTag used to define the script in the ScriptList of a GSUB or GPOS table.",
    check: |font| {
        unknown_tags(font, 0, "script", |axis| {
            let place = format!("the BaseScriptList table of the {} axis", axis.name);
            axis.records
                .iter()
                .map(|record| (place.clone(), record.0.clone()))
                .collect()
        })
    },
};

pub(crate) const LANG_SYS_RECORDS_SORTED: Rule = Rule {
    id: "base/lang-sys-records-sorted",
    source: section("BaseScript table"),
    requirement: Requirement::Defined,
    summary: "The BaseLangSys records are in alphabetical order of their tags.",
    quote: "The individual records stored in the BaseLangSys record array are listed alphabetically by baseLangSysTag.",
    check: |font| {
        each(font, |axis| {
            let lists = axis
                .scripts
                .iter()
                .map(|script| (script.place.clone(), &script.systems[..]));
            out_of_order(lists, "language system")
        })
    },
};

pub(crate) const BASE_VALUES_PRESENT: Rule = Rule {
    id: "base/base-values-present",
    source: section("BaseValues table"),
    requirement: Requirement::Must,
    summary: "Under an Axis table with baseline tags, each script must have a BaseValues table, with no NULL offset to a BaseCoord table.",
    quote: "However, if the offset is not NULL, then each script must specify coordinate positions for all baselines named in the BaseTagList.",
    check: |font| {
        each(font, |axis| {
            if axis.baselines.as_ref().is_none_or(Vec::is_empty) {
                return Vec::new();
            }
            let mut failures = Vec::new();
            for script in &axis.scripts {
                match &script.values {
                    None => failures.push(format!("{} has no BaseValues table", script.place)),
                    Some(values) if values.null > 0 => failures.push(format!(
                        "the BaseValues table of {} has {} NULL offsets to BaseCoord tables",
                        script.place, values.null
                    )),
                    Some(_) => {}
                }
            }
            failures
        })
    },
};

/// What `report` says of each BaseValues table under an Axis table with a
/// BaseTagList table, given how many baseline tags the list has.
fn each_values(font: &Sfnt<'_>, report: fn(&str, &Values, usize) -> Option<String>) -> Checked {
    let mut failures = Vec::new();
    for axis in axes(font)? {
        let Some(baselines) = &axis.baselines else {
            continue;
        };
        for script in &axis.scripts {
            if let Some(values) = &script.values {
                failures.extend(report(&script.place, values, baselines.len()));
            }
        }
    }
    Ok(failures)
}

pub(crate) const DEFAULT_BASELINE_INDEX: Rule = Rule {
    id: "base/default-baseline-index",
    source: section("BaseTagList table"),
    requirement: Requirement::Must,
    summary: "The defaultBaselineIndex of a BaseValues table must be the index of a baseline tag.",
    quote: "Each script in the BaseScriptList table must designate one of these BaseTagList baselines as its default, which a layout engine uses to align all glyphs in the script.",
    check: |font| {
        each_values(font, |place, values, tags| {
            (tags > 0 && usize::from(values.default) >= tags).then(|| {
                format!(
                    "the BaseValues table of {place} has the defaultBaselineIndex {}, and the BaseTagList table has {tags} tags",
                    values.default
                )
            })
        })
    },
};

pub(crate) const COORD_COUNT: Rule = Rule {
    id: "base/coord-count",
    source: section("BaseValues table"),
    requirement: Requirement::Must,
    summary: "The baseCoordCount of a BaseValues table must be the number of baseline tags.",
    quote: "The baseCoordCount field defines the total number of BaseCoord tables, which must equal the number of baseline tags in the BaseTagList table.",
    check: |font| {
        each_values(font, |place, values, tags| {
            (values.coords != tags).then(|| {
                format!(
                    "the BaseValues table of {place} has the baseCoordCount {}, and the BaseTagList table has {tags} tags",
                    values.coords
                )
            })
        })
    },
};

pub(crate) const FEAT_MIN_MAX_SORTED: Rule = Rule {
    id: "base/feat-min-max-sorted",
    source: section("The MinMax table and FeatMinMax record"),
    requirement: Requirement::Defined,
    summary: "The FeatMinMax records are in alphabetical order of their tags.",
    quote: "All FeatMinMax records are listed alphabetically by feature tag in an array (featMinMaxRecords) within the MinMax table.",
    check: |font| {
        each(font, |axis| {
            let lists = axis
                .scripts
                .iter()
                .flat_map(|script| &script.min_maxes)
                .map(|min_max| (min_max.place.clone(), &min_max.features[..]));
            out_of_order(lists, "feature")
        })
    },
};

pub(crate) const FEATURE_TAG: Rule = Rule {
    id: "base/feature-tag",
    source: section("The MinMax table and FeatMinMax record"),
    requirement: Requirement::Must,
    summary: "The tag of a FeatMinMax record must be a feature tag of the GSUB or the GPOS table.",
    quote: "4-byte feature identification tag — must match feature tag in FeatureList.",
    check: |font| {
        unknown_tags(font, 1, "feature", |axis| {
            axis.scripts
                .iter()
                .flat_map(|script| &script.min_maxes)
                .flat_map(|min_max| {
                    min_max
                        .features
                        .iter()
                        .map(|tag| (min_max.place.clone(), tag.clone()))
                })
                .collect()
        })
    },
};

pub(crate) const COORD_FORMAT: Rule = Rule {
    id: "base/coord-format",
    source: section("Min/max extents"),
    requirement: Requirement::Defined,
    summary: "The format of a BaseCoord table is 1, 2 or 3.",
    quote: "Three formats are defined for BaseCoord table data.",
    check: |font| {
        each(font, |axis| {
            axis.coords
                .iter()
                .filter(|coord| !(1..=3).contains(&coord.format))
                .map(|coord| format!("{} has the format {}", coord.place, coord.format))
                .collect()
        })
    },
};

pub(crate) const REFERENCE_GLYPH: Rule = Rule {
    id: "base/reference-glyph",
    source: section("BaseCoord format 2"),
    requirement: Requirement::Defined,
    summary: "The referenceGlyph of a BaseCoord table of the format 2 is a glyph of the font.",
    quote: "Glyph ID of control glyph.",
    check: |font| {
        let axes = axes(font)?;
        let glyphs = font.num_glyphs()?;
        let mut failures = Vec::new();
        for coord in axes.iter().flat_map(|axis| &axis.coords) {
            if let Some(glyph) = coord.glyph.filter(|&glyph| glyph >= glyphs) {
                failures.push(format!(
                    "{} has the referenceGlyph {glyph}, and the font has {glyphs} glyphs",
                    coord.place
                ));
            }
        }
        Ok(failures)
    },
};
