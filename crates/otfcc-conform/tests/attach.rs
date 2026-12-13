//! Rules on the attachment subtables of `GPOS`, of the lookup types 3 to
//! 6: each fails on a font broken in the one way it names.
#![allow(clippy::unwrap_used)]

mod support;

use otfcc_conform::Outcome;
use support::*;

const NONE: [&str; 0] = [];

const CURSIVE: u16 = 3;
const MARK_BASE: u16 = 4;
const MARK_LIGATURE: u16 = 5;
const MARK_MARK: u16 = 6;

fn count(length: usize) -> u16 {
    u16::try_from(length).unwrap()
}

/// What a font breaks whose `GPOS` has one lookup of `kind`.
fn gpos(kind: u16, subtables: &[Vec<u8>]) -> Vec<&'static str> {
    failures(&font(kind, subtables))
}

fn font(kind: u16, subtables: &[Vec<u8>]) -> Vec<u8> {
    let table = layout(
        tagged(&[], &[]),
        tagged(&[], &[(b"mark", feature(&[0]))]),
        &[lookup_of(kind, subtables)],
    );
    font_of(&[(b"GPOS", table)])
}

fn anchor(format: u16) -> Vec<u8> {
    match format {
        1 => words(&[1, 10, 20]),
        2 => words(&[2, 10, 20, 0]),
        _ => words(&[format, 10, 20, 0, 0]),
    }
}

/// `words_of`, then `anchor`, with each word of `words_of` that is
/// `ANCHOR` set to the offset of the anchor.
const ANCHOR: u16 = 0xFFFF;

fn with_anchor(words_of: &[u16], anchor: &[u8]) -> Vec<u8> {
    let at = count(2 * words_of.len());
    let mut table = words(
        &words_of
            .iter()
            .map(|&word| if word == ANCHOR { at } else { word })
            .collect::<Vec<_>>(),
    );
    table.extend(anchor);
    table
}

/// A CursivePosFormat1 subtable of `records` EntryExit records, each with
/// `anchor` for the entry and no exit.
fn cursive(coverage: Vec<u8>, records: u16, anchor: &[u8]) -> Vec<u8> {
    let mut words_of = vec![1, 0, records];
    words_of.extend((0..records).flat_map(|_| [ANCHOR, 0]));
    let mut subtable = with_anchor(&words_of, anchor);
    let at = count(subtable.len());
    put_u16(&mut subtable, 2, at);
    subtable.extend(coverage);
    subtable
}

/// A MarkArray table with a MarkRecord of each of `classes`.
fn mark_array(classes: &[u16], anchor: &[u8]) -> Vec<u8> {
    let mut words_of = vec![count(classes.len())];
    words_of.extend(classes.iter().flat_map(|&class| [class, ANCHOR]));
    with_anchor(&words_of, anchor)
}

/// A BaseArray or a Mark2Array table of `records` records, or a
/// LigatureAttach table of as many components.
fn base_array(records: u16, classes: u16, anchor: &[u8]) -> Vec<u8> {
    let mut words_of = vec![records];
    words_of.extend((0..records * classes).map(|_| ANCHOR));
    with_anchor(&words_of, anchor)
}

fn ligature_array(attaches: &[Vec<u8>]) -> Vec<u8> {
    offsets(&[count(attaches.len())], attaches)
}

/// A subtable of the lookup types 4 to 6.
fn marks(coverages: [Vec<u8>; 2], classes: u16, arrays: [Vec<u8>; 2]) -> Vec<u8> {
    let mut subtable = words(&[1, 0, 0, classes, 0, 0]);
    let [marks, bases] = &coverages;
    let [mark_array, base_array] = &arrays;
    for (at, part) in [(2, marks), (4, bases), (8, mark_array), (10, base_array)] {
        let offset = count(subtable.len());
        put_u16(&mut subtable, at, offset);
        subtable.extend(part);
    }
    subtable
}

fn two() -> [Vec<u8>; 2] {
    [coverage1(&[0, 1]), coverage1(&[2, 3])]
}

fn good_marks() -> Vec<u8> {
    let anchor = anchor(1);
    marks(
        two(),
        2,
        [mark_array(&[0, 1], &anchor), base_array(2, 2, &anchor)],
    )
}

fn good_ligatures() -> Vec<u8> {
    let anchor = anchor(1);
    let attach = || base_array(3, 2, &anchor);
    marks(
        two(),
        2,
        [
            mark_array(&[0, 1], &anchor),
            ligature_array(&[attach(), attach()]),
        ],
    )
}

const IDS: [&str; 7] = [
    "gpos/entry-exits-match-coverage",
    "gpos/mark-records-match-coverage",
    "gpos/mark-class",
    "gpos/base-records-match-coverage",
    "gpos/ligature-attaches-match-coverage",
    "gpos/mark2-records-match-coverage",
    "gpos/anchor-format",
];

#[test]
fn good_subtables_pass() {
    let lookups = [
        lookup_of(CURSIVE, &[cursive(coverage1(&[0, 1]), 2, &anchor(2))]),
        lookup_of(MARK_BASE, &[good_marks()]),
        lookup_of(MARK_LIGATURE, &[good_ligatures()]),
        lookup_of(MARK_MARK, &[good_marks()]),
    ];
    let table = layout(
        tagged(&[], &[]),
        tagged(&[], &[(b"mark", feature(&[0]))]),
        &lookups,
    );
    let font = font_of(&[(b"GPOS", table)]);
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
fn a_gpos_without_the_subtables_of_a_rule_is_not_judged() {
    let font = font(MARK_BASE, &[good_marks()]);
    for id in [
        "gpos/entry-exits-match-coverage",
        "gpos/ligature-attaches-match-coverage",
        "gpos/mark2-records-match-coverage",
    ] {
        assert!(
            matches!(outcome(&font, id), Outcome::NotApplicable(_)),
            "{id}"
        );
    }
}

#[test]
fn entry_exit_records_that_do_not_match_the_coverage_fail() {
    for records in [1, 3] {
        assert_eq!(
            gpos(CURSIVE, &[cursive(coverage1(&[0, 1]), records, &anchor(1))]),
            ["gpos/entry-exits-match-coverage"]
        );
    }
}

#[test]
fn mark_records_that_do_not_match_the_coverage_fail() {
    let anchor = anchor(1);
    for kind in [MARK_BASE, MARK_MARK] {
        for classes in [&[0][..], &[0, 1, 1]] {
            let arrays = [mark_array(classes, &anchor), base_array(2, 2, &anchor)];
            assert_eq!(
                gpos(kind, &[marks(two(), 2, arrays)]),
                ["gpos/mark-records-match-coverage"]
            );
        }
    }
}

#[test]
fn a_mark_class_beyond_the_class_count_fails() {
    let anchor = anchor(1);
    for kind in [MARK_BASE, MARK_MARK] {
        let arrays = [mark_array(&[0, 2], &anchor), base_array(2, 2, &anchor)];
        assert_eq!(gpos(kind, &[marks(two(), 2, arrays)]), ["gpos/mark-class"]);
    }
}

#[test]
fn base_records_that_do_not_match_the_coverage_fail() {
    let anchor = anchor(1);
    for records in [1, 3] {
        let arrays = || {
            [
                mark_array(&[0, 1], &anchor),
                base_array(records, 2, &anchor),
            ]
        };
        assert_eq!(
            gpos(MARK_BASE, &[marks(two(), 2, arrays())]),
            ["gpos/base-records-match-coverage"]
        );
        assert_eq!(
            gpos(MARK_MARK, &[marks(two(), 2, arrays())]),
            ["gpos/mark2-records-match-coverage"]
        );
    }
}

#[test]
fn ligature_attach_tables_that_do_not_match_the_coverage_fail() {
    let anchor = anchor(1);
    let attach = || base_array(1, 2, &anchor);
    for attaches in [vec![attach()], vec![attach(), attach(), attach()]] {
        let arrays = [mark_array(&[0, 1], &anchor), ligature_array(&attaches)];
        assert_eq!(
            gpos(MARK_LIGATURE, &[marks(two(), 2, arrays)]),
            ["gpos/ligature-attaches-match-coverage"]
        );
    }
}

#[test]
fn an_anchor_format_other_than_1_to_3_fails() {
    let (good, bad) = (anchor(3), anchor(4));
    assert_eq!(
        gpos(CURSIVE, &[cursive(coverage1(&[0, 1]), 2, &bad)]),
        ["gpos/anchor-format"]
    );
    let attach = |anchor| base_array(1, 2, anchor);
    for arrays in [
        [mark_array(&[0, 1], &bad), base_array(2, 2, &good)],
        [mark_array(&[0, 1], &good), base_array(2, 2, &bad)],
    ] {
        assert_eq!(
            gpos(MARK_BASE, &[marks(two(), 2, arrays)]),
            ["gpos/anchor-format"]
        );
    }
    let arrays = [
        mark_array(&[0, 1], &good),
        ligature_array(&[attach(&good), attach(&bad)]),
    ];
    assert_eq!(
        gpos(MARK_LIGATURE, &[marks(two(), 2, arrays)]),
        ["gpos/anchor-format"]
    );
}

#[test]
fn the_subtables_behind_extension_subtables_are_read() {
    let mut extension = words(&[1, CURSIVE, 0, 8]);
    extension.extend(cursive(coverage1(&[0, 1]), 1, &anchor(1)));
    assert_eq!(gpos(9, &[extension]), ["gpos/entry-exits-match-coverage"]);
}

#[test]
fn the_coverage_tables_of_the_subtables_are_checked() {
    let coverages = [coverage1(&[0, 1]), coverage1(&[3, 2])];
    let anchor = anchor(1);
    let arrays = [mark_array(&[0, 1], &anchor), base_array(2, 2, &anchor)];
    assert_eq!(
        gpos(MARK_BASE, &[marks(coverages, 2, arrays)]),
        ["layout/coverage-glyphs-sorted"]
    );
    assert_eq!(
        gpos(CURSIVE, &[cursive(coverage1(&[1, 0]), 2, &anchor)]),
        ["layout/coverage-glyphs-sorted"]
    );
}
