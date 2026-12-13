//! Rules of the chapter on the common layout table formats on the
//! FeatureVariations table of `GSUB` and `GPOS`, and on the feature
//! parameters.
use super::layout::{Table, section};
use crate::sfnt::{Sfnt, u16_at};
use crate::{Checked, Outcome, Requirement, Rule};

struct Substitution {
    place: String,
    version: (u16, u16),
    /// The featureIndex of each record.
    features: Vec<u16>,
}

/// A FeatureVariations table.
struct Variations {
    name: String,
    version: (u16, u16),
    /// How many features the FeatureList table has.
    features: usize,
    /// Where each condition table of the format 1 is, and its axisIndex.
    conditions: Vec<(String, u16)>,
    substitutions: Vec<Substitution>,
}

/// The Offset32 at `at`, as a count of bytes.
fn offset32(table: &Table<'_>, at: usize) -> Result<usize, Outcome> {
    Ok(usize::try_from(table.u32(at)?).unwrap_or(usize::MAX))
}

impl Variations {
    fn read(table: &Table<'_>, at: usize) -> Result<Self, Outcome> {
        let name = table.name();
        let features = match table.offset(6)? {
            0 => 0,
            list => usize::from(table.u16(list)?),
        };
        let mut read = Variations {
            name: name.clone(),
            version: (table.u16(at)?, table.u16(at + 2)?),
            features,
            conditions: Vec::new(),
            substitutions: Vec::new(),
        };
        for index in 0..offset32(table, at + 4)? {
            let record = at.saturating_add(8).saturating_add(index.saturating_mul(8));
            let place = format!("the record {index} of the FeatureVariations table of {name}");
            let set = offset32(table, record)?;
            if set != 0 {
                let set = at.saturating_add(set);
                for number in 0..usize::from(table.u16(set)?) {
                    let condition = set.saturating_add(offset32(table, set + 2 + 4 * number)?);
                    if table.u16(condition)? == 1 {
                        let place = format!("the condition {number} of {place}");
                        read.conditions.push((place, table.u16(condition + 2)?));
                    }
                }
            }
            let substitution = offset32(table, record.saturating_add(4))?;
            if substitution != 0 {
                let substitution = at.saturating_add(substitution);
                let features = (0..usize::from(table.u16(substitution + 4)?))
                    .map(|number| table.u16(substitution + 6 + 6 * number))
                    .collect::<Result<_, _>>()?;
                read.substitutions.push(Substitution {
                    place: format!("the FeatureTableSubstitution table of {place}"),
                    version: (table.u16(substitution)?, table.u16(substitution + 2)?),
                    features,
                });
            }
        }
        Ok(read)
    }
}

/// The FeatureVariations tables of the `GSUB` and the `GPOS` table.
fn find(font: &Sfnt<'_>) -> Result<Vec<Variations>, Outcome> {
    let mut found = Vec::new();
    for tag in [b"GSUB", b"GPOS"] {
        let Some(table) = Table::find(font, tag)? else {
            continue;
        };
        if (table.u16(0)?, table.u16(2)?) < (1, 1) {
            continue;
        }
        let offset = offset32(&table, 10)?;
        if offset != 0 {
            found.push(Variations::read(&table, offset)?);
        }
    }
    if found.is_empty() {
        return Err(Outcome::NotApplicable(
            "neither 'GSUB' nor 'GPOS' has a FeatureVariations table".to_owned(),
        ));
    }
    Ok(found)
}

/// What `report` says of each FeatureTableSubstitution table, given how
/// many features the FeatureList table has.
fn substitutions(font: &Sfnt<'_>, report: fn(&Substitution, usize) -> Vec<String>) -> Checked {
    let mut failures = Vec::new();
    for variations in find(font)? {
        for substitution in &variations.substitutions {
            failures.extend(report(substitution, variations.features));
        }
    }
    Ok(failures)
}

pub(crate) const FEATURE_VARIATIONS_VERSION: Rule = Rule {
    id: "layout/feature-variations-version",
    source: section("FeatureVariations table"),
    requirement: Requirement::Defined,
    summary: "The version of a FeatureVariations table is 1.0.",
    quote: "Major version of the FeatureVariations table — set to 1.",
    check: |font| {
        Ok(find(font)?
            .iter()
            .filter(|variations| variations.version != (1, 0))
            .map(|variations| {
                let (major, minor) = variations.version;
                format!(
                    "the FeatureVariations table of {} has the version {major}.{minor}",
                    variations.name
                )
            })
            .collect())
    },
};

pub(crate) const CONDITION_AXIS_INDEX: Rule = Rule {
    id: "layout/condition-axis-index",
    source: section("Condition table format 1: font variation axis range"),
    requirement: Requirement::Must,
    summary: "A font with a condition table of the format 1 must have an 'fvar' table, and the axisIndex must be less than its axisCount.",
    quote: "If a format 1 condition table is used, there must be an 'fvar' table in the font, and the axisIndex value (which is zero-based) must be less than the axisCount value in the 'fvar' table.",
    check: |font| {
        let found = find(font)?;
        let mut conditions = found.iter().flat_map(|variations| &variations.conditions);
        if !font.has(b"fvar") {
            return Ok(conditions
                .next()
                .map(|(place, _)| {
                    format!("{place} has the format 1, and the font has no 'fvar' table")
                })
                .into_iter()
                .collect());
        }
        let axes = u16_at(font.need(b"fvar", 10)?, 8);
        Ok(conditions
            .filter(|&&(_, axis)| axis >= axes)
            .map(|(place, axis)| {
                format!("{place} has the axisIndex {axis}, and 'fvar' has {axes} axes")
            })
            .collect())
    },
};

pub(crate) const FEATURE_SUBSTITUTION_VERSION: Rule = Rule {
    id: "layout/feature-substitution-version",
    source: section("FeatureTableSubstitution table"),
    requirement: Requirement::Defined,
    summary: "The version of a FeatureTableSubstitution table is 1.0.",
    quote: "Major version of the feature table substitution table — set to 1",
    check: |font| {
        substitutions(font, |substitution, _| {
            let (major, minor) = substitution.version;
            if (major, minor) == (1, 0) {
                Vec::new()
            } else {
                vec![format!(
                    "{} has the version {major}.{minor}",
                    substitution.place
                )]
            }
        })
    },
};

pub(crate) const FEATURE_SUBSTITUTIONS_SORTED: Rule = Rule {
    id: "layout/feature-substitutions-sorted",
    source: section("FeatureTableSubstitution table"),
    requirement: Requirement::Must,
    summary: "The records of a FeatureTableSubstitution table must be in increasing order of featureIndex, with no index twice.",
    quote: "Note that the records must be ordered in increasing order of the FeatureIndex values, and no two records may have the same FeatureIndex value.",
    check: |font| {
        substitutions(font, |substitution, _| {
            substitution
                .features
                .windows(2)
                .filter(|pair| pair[0] >= pair[1])
                .map(|pair| {
                    format!(
                        "{}: the featureIndex {} comes before {}",
                        substitution.place, pair[0], pair[1]
                    )
                })
                .collect()
        })
    },
};

pub(crate) const FEATURE_SUBSTITUTION_INDEX: Rule = Rule {
    id: "layout/feature-substitution-index",
    source: section("FeatureTableSubstitution table"),
    requirement: Requirement::Defined,
    summary: "The featureIndex of a FeatureTableSubstitutionRecord is the index of a feature of the FeatureList table.",
    quote: "The feature table index to match.",
    check: |font| {
        substitutions(font, |substitution, features| {
            substitution
                .features
                .iter()
                .filter(|&&feature| usize::from(feature) >= features)
                .map(|feature| {
                    format!(
                        "{} has the featureIndex {feature}, and the FeatureList table has {features} features",
                        substitution.place
                    )
                })
                .collect()
        })
    },
};

/// Whether the feature `tag` is one the feature registry defines a
/// feature parameters table for: 'size', 'ss01' to 'ss20' and 'cv01' to
/// 'cv99'.
fn has_parameters(tag: &str) -> bool {
    let number = || tag.get(2..).and_then(|digits| digits.parse::<u8>().ok());
    match tag.get(..2) {
        _ if tag == "size" => true,
        Some("ss") => number().is_some_and(|number| (1..=20).contains(&number)),
        Some("cv") => number().is_some_and(|number| (1..=99).contains(&number)),
        _ => false,
    }
}

pub(crate) const FEATURE_PARAMS_OFFSET: Rule = Rule {
    id: "layout/feature-params-offset",
    source: section("Feature table"),
    requirement: Requirement::Must,
    summary: "The featureParamsOffset of a feature that defines no feature parameters table must be NULL.",
    quote: "If a feature parameters table is not defined for a given feature, or if a feature parameters table is defined but not used in a given font, the featureParamsOffset field must be set to NULL.",
    check: |font| {
        let mut failures = Vec::new();
        let mut found = false;
        for tag in [b"GSUB", b"GPOS"] {
            let Some(table) = Table::find(font, tag)? else {
                continue;
            };
            found = true;
            let list = table.offset(6)?;
            if list == 0 {
                continue;
            }
            for (feature, offset) in table.tagged(list)? {
                let parameters = table.offset(list + offset)?;
                if parameters != 0 && !has_parameters(&feature) {
                    failures.push(format!(
                        "{}: the feature '{feature}' has the featureParamsOffset {parameters}",
                        table.name()
                    ));
                }
            }
        }
        if found {
            Ok(failures)
        } else {
            Err(Outcome::NotApplicable(
                "the font has neither a 'GSUB' nor a 'GPOS' table".to_owned(),
            ))
        }
    },
};
