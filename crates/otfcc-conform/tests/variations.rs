//! Rules on the FeatureVariations table and on the feature parameters of
//! `GSUB` and `GPOS`: each fails on a font broken in the one way it names.
#![allow(clippy::unwrap_used)]

mod support;

use otfcc_conform::Outcome;
use support::*;

const NONE: [&str; 0] = [];

fn count(length: usize) -> u16 {
    u16::try_from(length).unwrap()
}

fn long(value: usize) -> [u8; 4] {
    u32::try_from(value).unwrap().to_be_bytes()
}

/// `header`, then an Offset32 to each of `children`, then the children.
/// An empty child gets a NULL offset.
fn offsets32(header: &[u8], children: &[Vec<u8>]) -> Vec<u8> {
    let mut table = header.to_vec();
    let mut at = header.len() + 4 * children.len();
    for child in children {
        table.extend(long(if child.is_empty() { 0 } else { at }));
        at += child.len();
    }
    table.extend(children.iter().flatten());
    table
}

/// A condition table on the axis `axis`.
fn condition(format: u16, axis: u16) -> Vec<u8> {
    words(&[format, axis, 0xC000, 0x4000])
}

fn condition_set(conditions: &[Vec<u8>]) -> Vec<u8> {
    offsets32(&words(&[count(conditions.len())]), conditions)
}

/// A FeatureTableSubstitution table with a record of each of `features`.
fn substitution(version: [u16; 2], features: &[u16]) -> Vec<u8> {
    let mut table = words(&[version[0], version[1], count(features.len())]);
    let alternate = table.len() + 6 * features.len();
    for &feature in features {
        table.extend(feature.to_be_bytes());
        table.extend(long(alternate));
    }
    table.extend(feature(&[]));
    table
}

/// A FeatureVariations table: each record is a condition set and a
/// substitution.
fn variations(version: [u16; 2], records: &[[Vec<u8>; 2]]) -> Vec<u8> {
    let mut header = words(&version);
    header.extend(long(records.len()));
    offsets32(&header, &records.concat())
}

/// A `GSUB` table of version 1.1 with `features` and `variations`.
fn gsub(features: &[(&[u8; 4], Vec<u8>)], variations: Vec<u8>) -> Vec<u8> {
    let children = [tagged(&[], &[]), tagged(&[], features), words(&[0])];
    let mut table = words(&[1, 1]);
    let mut at = 14;
    for child in &children {
        table.extend(count(at).to_be_bytes());
        at += child.len();
    }
    table.extend(long(at));
    table.extend(children.concat());
    table.extend(variations);
    table
}

fn two() -> [(&'static [u8; 4], Vec<u8>); 2] {
    [(b"kern", feature(&[])), (b"liga", feature(&[]))]
}

/// A variable font with two axes and `gsub`.
fn variable(gsub: Vec<u8>) -> Vec<u8> {
    let mut tables = truetype();
    let mut fvar = vec![0; 16];
    put_u16(&mut fvar, 8, 2);
    tables.extend([(*b"fvar", fvar), (*b"STAT", vec![0; 20]), (*b"GSUB", gsub)]);
    put_u16(table(&mut tables, b"head"), 16, 2);
    let os2 = table(&mut tables, b"OS/2");
    set_os2_version(os2, 4);
    put_u16(os2, 62, 0x00C0);
    truetype_font(tables)
}

fn good_record() -> [Vec<u8>; 2] {
    [
        condition_set(&[condition(1, 0), condition(1, 1)]),
        substitution([1, 0], &[0, 1]),
    ]
}

/// What a variable font breaks whose FeatureVariations table is
/// `variations`.
fn broken(variations: Vec<u8>) -> Vec<&'static str> {
    failures(&variable(gsub(&two(), variations)))
}

const IDS: [&str; 5] = [
    "layout/feature-variations-version",
    "layout/condition-axis-index",
    "layout/feature-substitution-version",
    "layout/feature-substitutions-sorted",
    "layout/feature-substitution-index",
];

#[test]
fn a_good_table_passes() {
    let records = [good_record(), [Vec::new(), Vec::new()]];
    let font = variable(gsub(&two(), variations([1, 0], &records)));
    assert_eq!(failures(&font), NONE);
    for id in IDS {
        assert_eq!(outcome(&font, id), Outcome::Pass, "{id}");
    }
}

#[test]
fn a_font_without_a_feature_variations_table_is_not_judged() {
    let old = layout(tagged(&[], &[]), tagged(&[], &two()), &[]);
    let mut null = gsub(&two(), Vec::new());
    put_u32(&mut null, 10, 0);
    for font in [
        truetype_font(truetype()),
        font_of(&[(b"GSUB", old)]),
        font_of(&[(b"GSUB", null)]),
    ] {
        assert_eq!(failures(&font), NONE);
        for id in IDS {
            assert!(
                matches!(outcome(&font, id), Outcome::NotApplicable(_)),
                "{id}"
            );
        }
    }
}

#[test]
fn a_feature_variations_version_other_than_1_0_fails() {
    for version in [[1, 1], [2, 0]] {
        assert_eq!(
            broken(variations(version, &[good_record()])),
            ["layout/feature-variations-version"]
        );
    }
}

#[test]
fn an_axis_index_beyond_the_axes_fails() {
    let record = [
        condition_set(&[condition(1, 2)]),
        substitution([1, 0], &[0]),
    ];
    assert_eq!(
        broken(variations([1, 0], &[record])),
        ["layout/condition-axis-index"]
    );
}

#[test]
fn a_condition_on_an_axis_fails_without_fvar() {
    let table = gsub(&two(), variations([1, 0], &[good_record()]));
    assert_eq!(
        failures(&font_of(&[(b"GSUB", table)])),
        ["layout/condition-axis-index"]
    );
}

#[test]
fn a_condition_of_another_format_is_not_read() {
    let record = [
        condition_set(&[condition(2, 9)]),
        substitution([1, 0], &[0]),
    ];
    assert_eq!(broken(variations([1, 0], &[record])), NONE);
}

#[test]
fn a_feature_table_substitution_version_other_than_1_0_fails() {
    for version in [[1, 1], [2, 0]] {
        let record = [Vec::new(), substitution(version, &[0])];
        assert_eq!(
            broken(variations([1, 0], &[record])),
            ["layout/feature-substitution-version"]
        );
    }
}

#[test]
fn substitution_records_out_of_order_fail() {
    for features in [[1, 0], [1, 1]] {
        let record = [Vec::new(), substitution([1, 0], &features)];
        assert_eq!(
            broken(variations([1, 0], &[record])),
            ["layout/feature-substitutions-sorted"]
        );
    }
}

#[test]
fn a_substituted_feature_the_table_does_not_have_fails() {
    let record = [Vec::new(), substitution([1, 0], &[1, 2])];
    assert_eq!(
        broken(variations([1, 0], &[record])),
        ["layout/feature-substitution-index"]
    );
}

/// A Feature table with a feature parameters table.
fn with_params() -> Vec<u8> {
    words(&[4, 0, 0, 256])
}

#[test]
fn feature_parameters_fail_on_a_feature_that_defines_none() {
    for (tag, expected) in [
        (b"kern", &["layout/feature-params-offset"][..]),
        (b"ss00", &["layout/feature-params-offset"]),
        (b"ss21", &["layout/feature-params-offset"]),
        (b"cv00", &["layout/feature-params-offset"]),
        (b"size", &[]),
        (b"ss01", &[]),
        (b"ss20", &[]),
        (b"cv99", &[]),
    ] {
        let table = layout(tagged(&[], &[]), tagged(&[], &[(tag, with_params())]), &[]);
        assert_eq!(failures(&font_of(&[(b"GPOS", table)])), expected, "{tag:?}");
    }
}

#[test]
fn feature_parameters_are_not_judged_without_a_layout_table() {
    let font = truetype_font(truetype());
    assert!(matches!(
        outcome(&font, "layout/feature-params-offset"),
        Outcome::NotApplicable(_)
    ));
}
