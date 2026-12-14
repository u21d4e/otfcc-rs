//! Rules of the contextual subtables `GSUB` and `GPOS` share: each fails
//! on a font broken in the one way it names.
#![allow(clippy::unwrap_used)]

mod support;

use otfcc_conform::Outcome;
use support::*;

const NONE: [&str; 0] = [];

fn count(length: usize) -> u16 {
    u16::try_from(length).unwrap()
}

/// A SequenceRule or ClassSequenceRule table.
fn rule(glyphs: u16, input: &[u16], records: &[[u16; 2]]) -> Vec<u8> {
    let mut values = vec![glyphs, count(records.len())];
    values.extend(input);
    values.extend(records.iter().flatten());
    words(&values)
}

/// A ChainedSequenceRule or ChainedClassSequenceRule table with one glyph
/// before and one after the input sequence.
fn chained_rule(glyphs: u16, input: &[u16], records: &[[u16; 2]]) -> Vec<u8> {
    let mut values = vec![1, 0, glyphs];
    values.extend(input);
    values.extend([1, 1, count(records.len())]);
    values.extend(records.iter().flatten());
    words(&values)
}

fn rule_set(rules: &[Vec<u8>]) -> Vec<u8> {
    offsets(&[count(rules.len())], rules)
}

/// A subtable of `format` 1 or 2: a Coverage table, the ClassDef tables,
/// and a rule set for each of `sets`.
fn listed(format: u16, coverage: Vec<u8>, class_defs: &[Vec<u8>], sets: &[Vec<u8>]) -> Vec<u8> {
    let mut header = vec![format, 0];
    header.extend(class_defs.iter().map(|_| 0));
    header.push(count(sets.len()));
    let mut subtable = offsets(&header, sets);
    for (index, table) in [coverage].iter().chain(class_defs).enumerate() {
        let at = count(subtable.len());
        put_u16(&mut subtable, 2 + 2 * index, at);
        subtable.extend(table);
    }
    subtable
}

/// A SequenceContextFormat3 table.
fn format3(coverages: &[Vec<u8>], records: &[[u16; 2]]) -> Vec<u8> {
    let mut values = vec![3, count(coverages.len()), count(records.len())];
    let mut at = 2 * (3 + coverages.len() + 2 * records.len());
    for coverage in coverages {
        values.push(count(at));
        at += coverage.len();
    }
    values.extend(records.iter().flatten());
    let mut subtable = words(&values);
    subtable.extend(coverages.iter().flatten());
    subtable
}

/// A ChainedSequenceContextFormat3 table.
fn chained_format3(sequences: [&[Vec<u8>]; 3], records: &[[u16; 2]]) -> Vec<u8> {
    let tables: usize = sequences.iter().map(|sequence| sequence.len()).sum();
    let mut at = 2 * (5 + tables + 2 * records.len());
    let mut values = vec![3];
    for sequence in sequences {
        values.push(count(sequence.len()));
        for coverage in sequence {
            values.push(count(at));
            at += coverage.len();
        }
    }
    values.push(count(records.len()));
    values.extend(records.iter().flatten());
    let mut subtable = words(&values);
    subtable.extend(
        sequences
            .iter()
            .flat_map(|sequence| sequence.iter().flatten()),
    );
    subtable
}

fn extension(kind: u16, subtable: Vec<u8>) -> Vec<u8> {
    let mut table = words(&[1, kind, 0, 8]);
    table.extend(subtable);
    table
}

/// A table whose lookup 0 is of `kind` with `subtables`, and whose lookup
/// 1 has no subtable.
fn table(kind: u16, subtables: &[Vec<u8>]) -> Vec<u8> {
    layout(
        tagged(&[], &[]),
        tagged(&[], &[(b"calt", feature(&[0]))]),
        &[lookup_of(kind, subtables), lookup_of(1, &[])],
    )
}

/// What a font breaks whose `GSUB` has a contextual lookup, chained or
/// not, with `subtable`.
fn gsub(chained: bool, subtable: Vec<u8>) -> Vec<&'static str> {
    let kind = if chained { 6 } else { 5 };
    failures(&font_of(&[(b"GSUB", table(kind, &[subtable]))]))
}

fn two() -> Vec<u8> {
    coverage1(&[0, 1])
}

/// A ClassDef table with the classes 0, 1 and 2.
fn classes() -> Vec<u8> {
    ranges(&[[0, 0, 1], [1, 1, 2]])
}

/// A good subtable of each format, chained or not.
fn good(chained: bool) -> Vec<Vec<u8>> {
    let records = [[0, 1], [1, 1]];
    if chained {
        let set = || rule_set(&[chained_rule(2, &[1], &records)]);
        let class_defs = [classes(), classes(), classes()];
        vec![
            listed(1, two(), &[], &[set(), set()]),
            listed(2, two(), &class_defs, &[set(), set(), set()]),
            chained_format3([&[two()], &[two(), two()], &[two()]], &records),
        ]
    } else {
        let set = || rule_set(&[rule(2, &[1], &records), rule(1, &[], &[[0, 1]])]);
        vec![
            listed(1, two(), &[], &[set(), set()]),
            listed(2, two(), &[classes()], &[set(), set(), set()]),
            format3(&[two(), two()], &records),
        ]
    }
}

const IDS: [&str; 6] = [
    "layout/context-format",
    "layout/sequence-rule-sets-match-coverage",
    "layout/chained-sequence-rule-sets-match-coverage",
    "layout/input-glyph-count",
    "layout/sequence-index",
    "layout/sequence-lookup-index",
];

#[test]
fn good_contextual_subtables_pass() {
    let extended: Vec<Vec<u8>> = good(true).into_iter().map(|s| extension(8, s)).collect();
    let gpos = layout(
        tagged(&[], &[]),
        tagged(&[], &[(b"kern", feature(&[0]))]),
        &[
            lookup_of(7, &good(false)),
            lookup_of(8, &good(true)),
            lookup_of(9, &extended),
        ],
    );
    let extended: Vec<Vec<u8>> = good(false).into_iter().map(|s| extension(5, s)).collect();
    let gsub = layout(
        tagged(&[], &[]),
        tagged(&[], &[(b"calt", feature(&[0]))]),
        &[
            lookup_of(5, &good(false)),
            lookup_of(6, &good(true)),
            lookup_of(7, &extended),
        ],
    );
    let font = font_of(&[(b"GPOS", gpos), (b"GSUB", gsub)]);
    assert_eq!(failures(&font), NONE);
    for id in IDS {
        assert_eq!(outcome(&font, id), Outcome::Pass, "{id}");
    }
}

#[test]
fn a_font_without_layout_tables_is_not_judged() {
    let font = truetype_font(truetype());
    for id in IDS {
        assert!(
            matches!(outcome(&font, id), Outcome::NotApplicable(_)),
            "{id}"
        );
    }
}

#[test]
fn a_contextual_format_other_than_the_three_fails() {
    for chained in [false, true] {
        assert_eq!(gsub(chained, words(&[4, 0])), ["layout/context-format"]);
    }
    let gpos = table(9, &[extension(7, words(&[0, 0]))]);
    assert_eq!(
        failures(&font_of(&[(b"GPOS", gpos)])),
        ["layout/context-format"]
    );
}

#[test]
fn rule_sets_that_do_not_match_the_coverage_fail() {
    let set = rule_set(&[rule(1, &[], &[])]);
    assert_eq!(
        gsub(false, listed(1, two(), &[], std::slice::from_ref(&set))),
        ["layout/sequence-rule-sets-match-coverage"]
    );
    let set = rule_set(&[chained_rule(1, &[], &[])]);
    assert_eq!(
        gsub(true, listed(1, two(), &[], std::slice::from_ref(&set))),
        ["layout/chained-sequence-rule-sets-match-coverage"]
    );
}

#[test]
fn a_rule_set_offset_of_null_is_a_set_the_subtable_does_not_have() {
    let set = rule_set(&[rule(1, &[], &[[0, 9]])]);
    let mut subtable = listed(1, two(), &[], &[set.clone(), set]);
    put_u16(&mut subtable, 6, 0);
    put_u16(&mut subtable, 8, 0);
    assert_eq!(gsub(false, subtable), NONE);
}

#[test]
fn a_class_def_offset_of_null_breaks_only_the_rule_about_null_offsets() {
    let set = || rule_set(&[chained_rule(1, &[], &[])]);
    let class_defs = [classes(), classes(), classes()];
    let mut subtable = listed(2, two(), &class_defs, &[set(), set(), set()]);
    put_u16(&mut subtable, 4, 0);
    put_u16(&mut subtable, 8, 0);
    assert_eq!(gsub(true, subtable), ["otff/offset-not-null"]);
}

#[test]
fn an_input_sequence_of_no_glyph_fails() {
    let set = || rule_set(&[rule(0, &[], &[])]);
    assert_eq!(
        gsub(false, listed(1, two(), &[], &[set(), set()])),
        ["layout/input-glyph-count"]
    );
    assert_eq!(
        gsub(true, chained_format3([&[], &[], &[]], &[])),
        ["layout/input-glyph-count"]
    );
}

#[test]
fn a_sequence_index_outside_the_input_sequence_fails() {
    let set = || rule_set(&[rule(2, &[1], &[[2, 1]])]);
    assert_eq!(
        gsub(false, listed(1, two(), &[], &[set(), set()])),
        ["layout/sequence-index"]
    );
    let set = || rule_set(&[chained_rule(2, &[1], &[[2, 1]])]);
    assert_eq!(
        gsub(true, listed(1, two(), &[], &[set(), set()])),
        ["layout/sequence-index"]
    );
    assert_eq!(
        gsub(false, format3(&[two()], &[[1, 1]])),
        ["layout/sequence-index"]
    );
    assert_eq!(
        gsub(
            true,
            chained_format3([&[two()], &[two()], &[two()]], &[[1, 1]])
        ),
        ["layout/sequence-index"]
    );
}

#[test]
fn a_nested_lookup_outside_the_lookup_list_fails() {
    assert_eq!(
        gsub(false, format3(&[two()], &[[0, 2]])),
        ["layout/sequence-lookup-index"]
    );
    let set = || rule_set(&[chained_rule(1, &[], &[[0, 2]])]);
    assert_eq!(
        gsub(true, listed(1, two(), &[], &[set(), set()])),
        ["layout/sequence-lookup-index"]
    );
    let gpos = table(7, &[format3(&[two()], &[[0, 2]])]);
    assert_eq!(
        failures(&font_of(&[(b"GPOS", gpos)])),
        ["layout/sequence-lookup-index"]
    );
}

#[test]
fn the_coverage_and_class_def_tables_of_contexts_are_checked() {
    let unsorted = || coverage1(&[1, 0]);
    let set = || rule_set(&[rule(1, &[], &[])]);
    for (chained, subtable) in [
        (false, listed(1, unsorted(), &[], &[set(), set()])),
        (false, format3(&[two(), unsorted()], &[])),
        (true, chained_format3([&[unsorted()], &[two()], &[]], &[])),
        (
            true,
            chained_format3([&[], &[two()], &[two(), unsorted()]], &[]),
        ),
    ] {
        assert_eq!(gsub(chained, subtable), ["layout/coverage-glyphs-sorted"]);
    }
    let backwards = ranges(&[[1, 1, 2], [0, 0, 1]]);
    assert_eq!(
        gsub(
            false,
            listed(
                2,
                two(),
                std::slice::from_ref(&backwards),
                &[set(), set(), set()]
            )
        ),
        ["layout/class-ranges-sorted"]
    );
    let set = || rule_set(&[chained_rule(1, &[], &[])]);
    let class_defs = [classes(), classes(), backwards];
    let gpos = table(8, &[listed(2, two(), &class_defs, &[set(), set(), set()])]);
    assert_eq!(
        failures(&font_of(&[(b"GPOS", gpos)])),
        ["layout/class-ranges-sorted"]
    );
}

#[test]
fn a_contextual_subtable_that_ends_early_is_undecided() {
    let mut table = table(5, &[format3(&[two()], &[[0, 1]])]);
    let end = table.len() - 10;
    table.truncate(end);
    let font = font_of(&[(b"GSUB", table)]);
    assert_eq!(failures(&font), NONE);
    for id in ["layout/sequence-index", "layout/coverage-glyphs-sorted"] {
        assert!(matches!(outcome(&font, id), Outcome::Undecided(_)), "{id}");
    }
}
