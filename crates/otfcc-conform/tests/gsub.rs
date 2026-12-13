//! Rules of the `GSUB` chapter: each fails on a font broken in the one way
//! it names.
#![allow(clippy::unwrap_used)]

mod support;

use otfcc_conform::Outcome;
use support::*;

const NONE: [&str; 0] = [];

/// A `GSUB` table with `lookups` and no script.
fn table(lookups: &[Vec<u8>]) -> Vec<u8> {
    layout(
        tagged(&[], &[]),
        tagged(&[], &[(b"liga", feature(&[0]))]),
        lookups,
    )
}

/// What a font breaks whose `GSUB` has one lookup of `kind`.
fn gsub(kind: u16, subtables: &[Vec<u8>]) -> Vec<&'static str> {
    failures(&font_of(&[(b"GSUB", table(&[lookup_of(kind, subtables)]))]))
}

fn single1(coverage: Vec<u8>) -> Vec<u8> {
    let mut subtable = words(&[1, 6, 1]);
    subtable.extend(coverage);
    subtable
}

fn single2(coverage: Vec<u8>, substitutes: &[u16]) -> Vec<u8> {
    let count = u16::try_from(substitutes.len()).unwrap();
    let mut values = vec![2, 6 + 2 * count, count];
    values.extend(substitutes);
    let mut subtable = words(&values);
    subtable.extend(coverage);
    subtable
}

/// A subtable of format 1 with a table for each covered glyph: a
/// MultipleSubst, AlternateSubst or LigatureSubst subtable.
fn sets(coverage: Vec<u8>, children: &[Vec<u8>]) -> Vec<u8> {
    let mut subtable = offsets(&[1, 0, u16::try_from(children.len()).unwrap()], children);
    let at = u16::try_from(subtable.len()).unwrap();
    put_u16(&mut subtable, 2, at);
    subtable.extend(coverage);
    subtable
}

/// A count and that many glyphs: a Sequence or an AlternateSet table.
fn glyphs(glyphs: &[u16]) -> Vec<u8> {
    let mut values = vec![u16::try_from(glyphs.len()).unwrap()];
    values.extend(glyphs);
    words(&values)
}

/// A LigatureSet table with one ligature of two components.
fn ligature_set() -> Vec<u8> {
    offsets(&[1], &[words(&[1, 2, 0])])
}

fn extension(format: u16, kind: u16, subtable: Vec<u8>) -> Vec<u8> {
    let mut table = words(&[format, kind, 0, 8]);
    table.extend(subtable);
    table
}

fn reverse(
    coverage: Vec<u8>,
    backtrack: &[Vec<u8>],
    lookahead: &[Vec<u8>],
    substitutes: &[u16],
) -> Vec<u8> {
    let count = |length: usize| u16::try_from(length).unwrap();
    let header = 2 * (5 + backtrack.len() + lookahead.len() + substitutes.len());
    let mut at = count(header + coverage.len());
    let mut place = |table: &Vec<u8>| {
        let offset = at;
        at += count(table.len());
        offset
    };
    let mut values = vec![1, count(header), count(backtrack.len())];
    values.extend(backtrack.iter().map(&mut place));
    values.push(count(lookahead.len()));
    values.extend(lookahead.iter().map(&mut place));
    values.push(count(substitutes.len()));
    values.extend(substitutes);
    let mut subtable = words(&values);
    subtable.extend(coverage);
    subtable.extend(backtrack.iter().chain(lookahead).flatten());
    subtable
}

#[test]
fn good_subtables_of_each_type_pass() {
    let two = || coverage1(&[0, 1]);
    let lookups = [
        lookup_of(1, &[single1(two()), single2(two(), &[1, 0])]),
        lookup_of(2, &[sets(two(), &[glyphs(&[0, 1]), glyphs(&[1])])]),
        lookup_of(3, &[sets(two(), &[glyphs(&[0, 1]), glyphs(&[])])]),
        lookup_of(4, &[sets(two(), &[ligature_set(), ligature_set()])]),
        lookup_of(
            7,
            &[
                extension(1, 1, single1(two())),
                extension(1, 1, single2(two(), &[1, 0])),
            ],
        ),
        lookup_of(
            8,
            &[reverse(two(), &[coverage1(&[0])], &[two(), two()], &[1, 0])],
        ),
    ];
    let font = font_of(&[(b"GSUB", table(&lookups))]);
    assert_eq!(failures(&font), NONE);
    for id in [
        "gsub/version",
        "gsub/lookup-type",
        "gsub/subtable-format",
        "gsub/single-substitutes-match-coverage",
        "gsub/sequence-glyph-count",
        "gsub/sequences-match-coverage",
        "gsub/alternate-sets-match-coverage",
        "gsub/ligature-sets-match-coverage",
        "gsub/extension-format",
        "gsub/extension-lookup-type",
        "gsub/extension-types-same",
        "gsub/reverse-substitutes-match-coverage",
        "layout/coverage-glyphs-sorted",
    ] {
        assert_eq!(outcome(&font, id), Outcome::Pass, "{id}");
    }
}

#[test]
fn a_font_without_gsub_is_not_judged() {
    let font = truetype_font(truetype());
    assert!(matches!(
        outcome(&font, "gsub/version"),
        Outcome::NotApplicable(_)
    ));
}

#[test]
fn a_gsub_version_other_than_1_0_and_1_1_fails() {
    let good = || table(&[lookup_of(1, &[single1(coverage1(&[0]))])]);
    let mut newer = good();
    newer.splice(10..10, [0; 4]);
    put_u16(&mut newer, 2, 1);
    for at in [4, 6, 8] {
        let offset = u16_at(&newer, at) + 4;
        put_u16(&mut newer, at, offset);
    }
    assert_eq!(failures(&font_of(&[(b"GSUB", newer)])), NONE);
    for (major, minor) in [(1, 2), (2, 0), (0, 0)] {
        let mut table = good();
        put_u16(&mut table, 0, major);
        put_u16(&mut table, 2, minor);
        assert_eq!(
            failures(&font_of(&[(b"GSUB", table)])),
            ["gsub/version"],
            "{major}.{minor}"
        );
    }
}

#[test]
fn a_lookup_type_outside_1_to_8_fails() {
    for kind in [0, 9] {
        assert_eq!(gsub(kind, &[words(&[1, 0])]), ["gsub/lookup-type"]);
    }
}

#[test]
fn a_subtable_format_the_type_does_not_have_fails() {
    let mut single = single1(coverage1(&[0]));
    put_u16(&mut single, 0, 3);
    assert_eq!(gsub(1, &[single]), ["gsub/subtable-format"]);
    for kind in [2, 3, 4, 8] {
        assert_eq!(gsub(kind, &[words(&[2, 0])]), ["gsub/subtable-format"]);
    }
}

#[test]
fn single_substitutes_that_do_not_match_the_coverage_fail() {
    assert_eq!(
        gsub(1, &[single2(coverage1(&[0, 1]), &[1])]),
        ["gsub/single-substitutes-match-coverage"]
    );
    assert_eq!(
        gsub(7, &[extension(1, 1, single2(coverage1(&[0]), &[1, 0]))]),
        ["gsub/single-substitutes-match-coverage"]
    );
}

#[test]
fn an_empty_sequence_fails() {
    assert_eq!(
        gsub(2, &[sets(coverage1(&[0]), &[glyphs(&[])])]),
        ["gsub/sequence-glyph-count"]
    );
}

#[test]
fn tables_that_do_not_match_the_coverage_fail() {
    let one = || glyphs(&[1]);
    for (kind, set, id) in [
        (2, one(), "gsub/sequences-match-coverage"),
        (3, one(), "gsub/alternate-sets-match-coverage"),
        (4, ligature_set(), "gsub/ligature-sets-match-coverage"),
    ] {
        assert_eq!(
            gsub(
                kind,
                &[sets(coverage1(&[0, 1]), std::slice::from_ref(&set))]
            ),
            [id]
        );
        assert_eq!(gsub(kind, &[sets(ranges(&[[0, 0, 0]]), &[set])]), NONE);
    }
}

#[test]
fn an_extension_format_other_than_1_fails() {
    assert_eq!(
        gsub(7, &[extension(2, 1, single1(coverage1(&[0])))]),
        ["gsub/extension-format"]
    );
}

#[test]
fn an_extension_of_an_extension_fails() {
    let inner = extension(1, 1, single1(coverage1(&[0])));
    assert_eq!(
        gsub(7, &[extension(1, 7, inner)]),
        ["gsub/extension-lookup-type"]
    );
}

#[test]
fn extension_subtables_of_different_types_fail() {
    let single = extension(1, 1, single1(coverage1(&[0])));
    let multiple = extension(1, 2, sets(coverage1(&[0]), &[glyphs(&[1])]));
    assert_eq!(gsub(7, &[single, multiple]), ["gsub/extension-types-same"]);
}

#[test]
fn reverse_substitutes_that_do_not_match_the_coverage_fail() {
    assert_eq!(
        gsub(8, &[reverse(coverage1(&[0, 1]), &[], &[], &[1])]),
        ["gsub/reverse-substitutes-match-coverage"]
    );
}

#[test]
fn the_coverage_tables_of_gsub_are_checked() {
    let unsorted = || coverage1(&[1, 0]);
    let good = || coverage1(&[0, 1]);
    for (kind, subtable) in [
        (1, single1(unsorted())),
        (4, sets(unsorted(), &[ligature_set(), ligature_set()])),
        (7, extension(1, 1, single2(unsorted(), &[0, 1]))),
        (8, reverse(unsorted(), &[], &[], &[0, 1])),
        (8, reverse(good(), &[unsorted()], &[], &[0, 1])),
        (
            8,
            reverse(good(), &[good()], &[good(), unsorted()], &[0, 1]),
        ),
    ] {
        assert_eq!(
            gsub(kind, &[subtable]),
            ["layout/coverage-glyphs-sorted"],
            "type {kind}"
        );
    }
    assert_eq!(
        gsub(1, &[single1(ranges(&[[0, 0, 1]]))]),
        ["layout/coverage-start-index"]
    );
}

#[test]
fn a_subtable_that_ends_early_is_undecided() {
    let mut table = table(&[lookup_of(1, &[single2(coverage1(&[0, 1]), &[1, 0])])]);
    table.truncate(table.len() - 2);
    let font = font_of(&[(b"GSUB", table)]);
    assert_eq!(failures(&font), NONE);
    for id in [
        "gsub/single-substitutes-match-coverage",
        "layout/coverage-glyphs-sorted",
    ] {
        assert!(matches!(outcome(&font, id), Outcome::Undecided(_)), "{id}");
    }
}
