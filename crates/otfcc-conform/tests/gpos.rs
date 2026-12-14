//! Rules of the `GPOS` chapter: each fails on a font broken in the one way
//! it names.
#![allow(clippy::unwrap_used)]

mod support;

use otfcc_conform::Outcome;
use support::*;

const NONE: [&str; 0] = [];

fn count(length: usize) -> u16 {
    u16::try_from(length).unwrap()
}

/// A `GPOS` table with `lookups` and no script.
fn table(lookups: &[Vec<u8>]) -> Vec<u8> {
    layout(
        tagged(&[], &[]),
        tagged(&[], &[(b"kern", feature(&[0]))]),
        lookups,
    )
}

/// What a font breaks whose `GPOS` has one lookup of `kind`.
fn gpos(kind: u16, subtables: &[Vec<u8>]) -> Vec<&'static str> {
    failures(&font_of(&[(b"GPOS", table(&[lookup_of(kind, subtables)]))]))
}

/// A SinglePosFormat1 subtable.
fn single1(coverage: Vec<u8>, value_format: u16, values: &[u16]) -> Vec<u8> {
    let mut words_of = vec![1, 6 + 2 * count(values.len()), value_format];
    words_of.extend(values);
    let mut subtable = words(&words_of);
    subtable.extend(coverage);
    subtable
}

/// A SinglePosFormat2 subtable with `records` ValueRecords of one value.
fn single2(coverage: Vec<u8>, records: u16) -> Vec<u8> {
    let mut words_of = vec![2, 8 + 2 * records, 0x0004, records];
    words_of.extend((0..records).map(|_| 10));
    let mut subtable = words(&words_of);
    subtable.extend(coverage);
    subtable
}

/// A PairSet table of `records`: a second glyph, then the values.
fn pair_set(records: &[&[u16]]) -> Vec<u8> {
    let mut words_of = vec![count(records.len())];
    words_of.extend(records.iter().copied().flatten());
    words(&words_of)
}

fn pair1(coverage: Vec<u8>, formats: [u16; 2], sets: &[Vec<u8>]) -> Vec<u8> {
    let mut subtable = offsets(&[1, 0, formats[0], formats[1], count(sets.len())], sets);
    let at = count(subtable.len());
    put_u16(&mut subtable, 2, at);
    subtable.extend(coverage);
    subtable
}

/// A PairPosFormat2 subtable whose records have one value for the first
/// glyph.
fn pair2(coverage: Vec<u8>, class_defs: [Vec<u8>; 2], counts: [u16; 2]) -> Vec<u8> {
    let mut words_of = vec![2, 0, 0x0004, 0, 0, 0, counts[0], counts[1]];
    words_of.extend((0..counts[0] * counts[1]).map(|_| 10));
    let mut subtable = words(&words_of);
    for (at, part) in [(2, &coverage), (8, &class_defs[0]), (10, &class_defs[1])] {
        let offset = count(subtable.len());
        put_u16(&mut subtable, at, offset);
        subtable.extend(part);
    }
    subtable
}

fn extension(format: u16, kind: u16, subtable: Vec<u8>) -> Vec<u8> {
    let mut table = words(&[format, kind, 0, 8]);
    table.extend(subtable);
    table
}

fn two() -> Vec<u8> {
    coverage1(&[0, 1])
}

/// A ClassDef table with the classes 0, 1 and 2.
fn classes() -> Vec<u8> {
    ranges(&[[0, 0, 1], [1, 1, 2]])
}

fn good_pair1() -> Vec<u8> {
    let set = || pair_set(&[&[1, 9, 9, 9], &[2, 8, 8, 8]]);
    pair1(two(), [0x0005, 0x0001], &[set(), set()])
}

const IDS: [&str; 12] = [
    "gpos/version",
    "gpos/lookup-type",
    "gpos/subtable-format",
    "gpos/value-format-reserved",
    "gpos/single-values-match-coverage",
    "gpos/pair-sets-match-coverage",
    "gpos/pair-values-sorted",
    "gpos/class1-count",
    "gpos/class2-count",
    "gpos/extension-format",
    "gpos/extension-lookup-type",
    "gpos/extension-types-same",
];

#[test]
fn good_subtables_pass() {
    let lookups = [
        lookup_of(1, &[single1(two(), 0x0005, &[1, 2]), single2(two(), 2)]),
        lookup_of(
            2,
            &[good_pair1(), pair2(two(), [classes(), classes()], [3, 3])],
        ),
        lookup_of(3, &[words(&[1, 6, 0, 1, 0])]),
        lookup_of(
            9,
            &[
                extension(1, 2, good_pair1()),
                extension(1, 2, pair2(two(), [classes(), classes()], [3, 3])),
            ],
        ),
    ];
    let font = font_of(&[(b"GPOS", table(&lookups))]);
    assert_eq!(failures(&font), NONE);
    for id in IDS {
        assert_eq!(outcome(&font, id), Outcome::Pass, "{id}");
    }
}

#[test]
fn a_font_without_gpos_is_not_judged() {
    let font = truetype_font(truetype());
    for id in IDS {
        assert!(
            matches!(outcome(&font, id), Outcome::NotApplicable(_)),
            "{id}"
        );
    }
}

#[test]
fn a_gpos_version_other_than_1_0_and_1_1_fails() {
    let good = || table(&[lookup_of(1, &[single2(two(), 2)])]);
    let mut newer = good();
    newer.splice(10..10, [0; 4]);
    put_u16(&mut newer, 2, 1);
    for at in [4, 6, 8] {
        let offset = u16_at(&newer, at) + 4;
        put_u16(&mut newer, at, offset);
    }
    assert_eq!(failures(&font_of(&[(b"GPOS", newer)])), NONE);
    for (major, minor) in [(1, 2), (2, 0), (0, 0)] {
        let mut table = good();
        put_u16(&mut table, 0, major);
        put_u16(&mut table, 2, minor);
        assert_eq!(
            failures(&font_of(&[(b"GPOS", table)])),
            ["gpos/version"],
            "{major}.{minor}"
        );
    }
}

#[test]
fn a_lookup_type_outside_1_to_9_fails() {
    for kind in [0, 10] {
        assert_eq!(gpos(kind, &[words(&[1, 0])]), ["gpos/lookup-type"]);
    }
}

#[test]
fn a_subtable_format_the_type_does_not_have_fails() {
    for kind in [1, 2] {
        assert_eq!(gpos(kind, &[words(&[3, 0])]), ["gpos/subtable-format"]);
    }
    for kind in [3, 4, 5, 6] {
        assert!(!gpos(kind, &[words(&[1, 0])]).contains(&"gpos/subtable-format"));
        assert_eq!(gpos(kind, &[words(&[2, 0])]), ["gpos/subtable-format"]);
    }
}

#[test]
fn a_reserved_value_format_bit_fails() {
    assert_eq!(
        gpos(1, &[single1(two(), 0x0100, &[])]),
        ["gpos/value-format-reserved"]
    );
    let set = || pair_set(&[&[1]]);
    assert_eq!(
        gpos(2, &[pair1(two(), [0, 0x8000], &[set(), set()])]),
        ["gpos/value-format-reserved"]
    );
}

#[test]
fn value_records_that_do_not_match_the_coverage_fail() {
    assert_eq!(
        gpos(1, &[single2(two(), 1)]),
        ["gpos/single-values-match-coverage"]
    );
    assert_eq!(
        gpos(9, &[extension(1, 1, single2(two(), 3))]),
        ["gpos/single-values-match-coverage"]
    );
}

#[test]
fn pair_sets_that_do_not_match_the_coverage_fail() {
    assert_eq!(
        gpos(2, &[pair1(two(), [4, 0], &[pair_set(&[&[1, 9]])])]),
        ["gpos/pair-sets-match-coverage"]
    );
}

#[test]
fn pair_values_out_of_order_fail() {
    let set = || pair_set(&[&[2, 1, 1, 1], &[1, 9, 9, 9]]);
    assert_eq!(
        gpos(2, &[pair1(two(), [0x0005, 0x0001], &[set(), set()])]),
        ["gpos/pair-values-sorted"]
    );
    let set = || pair_set(&[&[2], &[2]]);
    assert_eq!(
        gpos(2, &[pair1(two(), [0, 0], &[set(), set()])]),
        ["gpos/pair-values-sorted"]
    );
}

#[test]
fn class_counts_that_do_not_match_the_class_def_tables_fail() {
    for (counts, id) in [
        ([2, 3], "gpos/class1-count"),
        ([4, 3], "gpos/class1-count"),
        ([3, 2], "gpos/class2-count"),
        ([3, 4], "gpos/class2-count"),
    ] {
        assert_eq!(
            gpos(2, &[pair2(two(), [classes(), classes()], counts)]),
            [id]
        );
    }
    assert_eq!(
        gpos(2, &[pair2(two(), [ranges(&[]), classes()], [1, 3])]),
        NONE
    );
}

#[test]
fn an_extension_format_other_than_1_fails() {
    assert_eq!(
        gpos(9, &[extension(2, 1, single2(two(), 2))]),
        ["gpos/extension-format"]
    );
}

#[test]
fn an_extension_of_an_extension_fails() {
    let inner = extension(1, 1, single2(two(), 2));
    assert_eq!(
        gpos(9, &[extension(1, 9, inner)]),
        ["gpos/extension-lookup-type"]
    );
}

#[test]
fn extension_subtables_of_different_types_fail() {
    let single = extension(1, 1, single2(two(), 2));
    let pair = extension(1, 2, good_pair1());
    assert_eq!(gpos(9, &[single, pair]), ["gpos/extension-types-same"]);
}

#[test]
fn the_coverage_and_class_def_tables_of_gpos_are_checked() {
    let unsorted = || coverage1(&[1, 0]);
    let set = || pair_set(&[&[1, 9]]);
    for (kind, subtable) in [
        (1, single1(unsorted(), 0, &[])),
        (1, single2(unsorted(), 2)),
        (2, pair1(unsorted(), [4, 0], &[set(), set()])),
        (2, pair2(unsorted(), [classes(), classes()], [3, 3])),
        (9, extension(1, 1, single2(unsorted(), 2))),
    ] {
        assert_eq!(
            gpos(kind, &[subtable]),
            ["layout/coverage-glyphs-sorted"],
            "type {kind}"
        );
    }
    let backwards = ranges(&[[1, 1, 2], [0, 0, 1]]);
    assert_eq!(
        gpos(2, &[pair2(two(), [classes(), backwards], [3, 3])]),
        ["layout/class-ranges-sorted"]
    );
}

#[test]
fn a_subtable_that_ends_early_is_undecided() {
    let mut table = table(&[lookup_of(2, &[good_pair1()])]);
    table.truncate(table.len() - 2);
    let font = font_of(&[(b"GPOS", table)]);
    assert_eq!(failures(&font), NONE);
    for id in ["gpos/pair-values-sorted", "layout/coverage-glyphs-sorted"] {
        assert!(matches!(outcome(&font, id), Outcome::Undecided(_)), "{id}");
    }
}
