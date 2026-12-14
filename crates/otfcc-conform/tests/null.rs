//! The rule about offsets that are NULL though nothing says they may be.
#![allow(clippy::unwrap_used)]

mod support;

use otfcc_conform::Outcome;
use support::*;

const RULE: &str = "otff/offset-not-null";
const NONE: [&str; 0] = [];

/// A Script table with a default LangSys of no feature.
fn script() -> Vec<u8> {
    words(&[4, 0, 0, 0xFFFF, 0])
}

/// A `GSUB` or `GPOS` table with one script, one feature and `lookups`.
fn table(lookups: &[Vec<u8>]) -> Vec<u8> {
    layout(
        tagged(&[], &[(b"latn", script())]),
        tagged(&[], &[(b"liga", feature(&[0]))]),
        lookups,
    )
}

/// What a font breaks whose table `tag` has one lookup of `kind` with
/// `subtable`.
fn breaks(tag: &[u8; 4], kind: u16, subtable: Vec<u8>) -> Vec<&'static str> {
    failures(&font_of(&[(tag, table(&[lookup_of(kind, &[subtable])]))]))
}

/// `values` and then `tables`.
fn with(values: &[u16], tables: &[Vec<u8>]) -> Vec<u8> {
    [words(values), tables.concat()].concat()
}

/// Whether the subtable is clean as it is and breaks the rule once the
/// offset at `at` is NULL.
fn only_null_breaks(tag: &[u8; 4], kind: u16, mut subtable: Vec<u8>, at: usize) {
    assert_eq!(breaks(tag, kind, subtable.clone()), NONE);
    put_u16(&mut subtable, at, 0);
    assert!(breaks(tag, kind, subtable).contains(&RULE));
}

#[test]
fn a_font_without_layout_tables_is_not_judged() {
    assert!(matches!(
        outcome(&truetype_font(truetype()), RULE),
        Outcome::NotApplicable(_)
    ));
}

#[test]
fn a_null_offset_to_a_list_of_the_header_fails() {
    for at in [4, 6, 8] {
        let mut gsub = table(&[]);
        put_u16(&mut gsub, at, 0);
        assert!(failures(&font_of(&[(b"GPOS", gsub)])).contains(&RULE));
    }
}

#[test]
fn a_null_offset_to_a_lang_sys_fails_but_for_the_default() {
    let font = |script: Vec<u8>| {
        let gsub = layout(tagged(&[], &[(b"latn", script)]), tagged(&[], &[]), &[]);
        failures(&font_of(&[(b"GSUB", gsub)]))
    };
    let lang_sys = words(&[0, 0xFFFF, 0]);
    assert_eq!(font(tagged(&[0], &[(b"DEU ", lang_sys.clone())])), NONE);
    let mut script = tagged(&[0], &[(b"DEU ", lang_sys)]);
    put_u16(&mut script, 8, 0);
    assert!(font(script).contains(&RULE));
}

#[test]
fn a_null_offset_to_a_lookup_or_a_subtable_fails() {
    let single = with(&[1, 6, 0], &[coverage1(&[0])]);
    let mut lookup = lookup_of(1, std::slice::from_ref(&single));
    put_u16(&mut lookup, 6, 0);
    assert!(failures(&font_of(&[(b"GSUB", table(&[lookup]))])).contains(&RULE));
    let mut gsub = table(&[lookup_of(1, &[single])]);
    let lookups = usize::from(u16_at(&gsub, 8));
    put_u16(&mut gsub, lookups + 2, 0);
    assert!(failures(&font_of(&[(b"GSUB", gsub)])).contains(&RULE));
}

#[test]
fn a_null_offset_of_a_substitution_subtable_fails() {
    let single = with(&[1, 6, 0], &[coverage1(&[0])]);
    only_null_breaks(b"GSUB", 1, single, 2);
    let multiple = with(&[1, 12, 1, 8], &[words(&[1, 1]), coverage1(&[0])]);
    only_null_breaks(b"GSUB", 2, multiple.clone(), 2);
    only_null_breaks(b"GSUB", 2, multiple, 6);
    let ligature = with(&[1, 16, 1, 8], &[words(&[1, 4, 1, 1]), coverage1(&[0])]);
    only_null_breaks(b"GSUB", 4, ligature.clone(), 6);
    only_null_breaks(b"GSUB", 4, ligature, 10);
    let reverse = with(&[1, 14, 1, 14, 0, 1, 1], &[coverage1(&[0])]);
    only_null_breaks(b"GSUB", 8, reverse, 6);
}

#[test]
fn a_null_extension_offset_fails() {
    let single = with(&[1, 6, 0], &[coverage1(&[0])]);
    let extension = with(&[1, 1, 0, 8], &[single]);
    only_null_breaks(b"GSUB", 7, extension, 6);
}

#[test]
fn a_null_offset_of_a_positioning_subtable_fails() {
    let single = with(&[1, 6, 0], &[coverage1(&[0])]);
    only_null_breaks(b"GPOS", 1, single, 2);
    let class_def = words(&[2, 0]);
    let pair = with(
        &[2, 16, 0, 0, 22, 26, 1, 1],
        &[coverage1(&[0]), class_def.clone(), class_def],
    );
    only_null_breaks(b"GPOS", 2, pair.clone(), 8);
    only_null_breaks(b"GPOS", 2, pair, 10);
    let anchor = words(&[1, 0, 0]);
    // A MarkArray of one record, then a BaseArray whose one anchor is NULL.
    let marks = with(
        &[1, 12, 18, 1, 24, 36],
        &[
            coverage1(&[0]),
            coverage1(&[1]),
            with(&[1, 0, 6], &[anchor]),
            words(&[1, 0]),
        ],
    );
    only_null_breaks(b"GPOS", 4, marks.clone(), 8);
    only_null_breaks(b"GPOS", 4, marks.clone(), 10);
    only_null_breaks(b"GPOS", 4, marks, 24 + 4);
}

#[test]
fn a_null_offset_that_is_said_to_be_allowed_passes() {
    // Both anchors of an EntryExit record.
    let cursive = with(&[1, 10, 1, 0, 0], &[coverage1(&[0])]);
    assert_eq!(breaks(b"GPOS", 3, cursive), NONE);
    // The rule set of a glyph that starts no context.
    let context = with(&[1, 8, 1, 0], &[coverage1(&[0])]);
    assert_eq!(breaks(b"GSUB", 5, context), NONE);
}

#[test]
fn a_null_class_def_offset_of_a_context_fails() {
    let class_def = words(&[2, 0]);
    let context = with(&[2, 10, 16, 1, 0], &[coverage1(&[0]), class_def.clone()]);
    only_null_breaks(b"GSUB", 5, context, 4);
    let chained = with(&[2, 14, 20, 20, 20, 1, 0], &[coverage1(&[0]), class_def]);
    for at in [4, 6, 8] {
        only_null_breaks(b"GPOS", 8, chained.clone(), at);
    }
}

#[test]
fn a_null_offset_in_gdef_fails_below_the_header() {
    let attach_list = with(&[10, 1, 6, 1, 0], &[coverage1(&[0])]);
    let gdef = |list: &[u8]| {
        let table = with(&[1, 0, 0, 12, 0, 0], &[list.to_vec()]);
        failures(&font_of(&[(b"GDEF", table)]))
    };
    assert_eq!(gdef(&attach_list), NONE);
    for at in [0, 4] {
        let mut list = attach_list.clone();
        put_u16(&mut list, at, 0);
        assert!(gdef(&list).contains(&RULE));
    }
}

#[test]
fn a_null_offset_in_base_fails_where_none_is_allowed() {
    let script = words(&[0, 0, 0]);
    let axis = |scripts: u16| {
        with(
            &[1, 0, 8, 0, 0, scripts],
            &[tagged(&[], &[(b"latn", script.clone())])],
        )
    };
    assert_eq!(failures(&font_of(&[(b"BASE", axis(4))])), NONE);
    assert!(failures(&font_of(&[(b"BASE", axis(0))])).contains(&RULE));
    let mut table = axis(4);
    put_u16(&mut table, 12 + 6, 0);
    assert!(failures(&font_of(&[(b"BASE", table)])).contains(&RULE));
}

#[test]
fn a_null_offset_of_feature_variations_fails_below_its_records() {
    let font = |variations: Vec<u8>| {
        let single = with(&[1, 6, 0], &[coverage1(&[0])]);
        let plain = table(&[lookup_of(1, &[single])]);
        let mut gsub = words(&[1, 1]);
        for at in [4, 6, 8] {
            gsub.extend(words(&[u16_at(&plain, at) + 4]));
        }
        gsub.extend(u32::try_from(plain.len() + 4).unwrap().to_be_bytes());
        gsub.extend(&plain[10..]);
        gsub.extend(variations);
        failures(&font_of(&[(b"GSUB", gsub)]))
    };
    // A record with neither a condition set nor a substitution table.
    assert_eq!(font(with(&[1, 0, 0, 1, 0, 0, 0, 0], &[])), NONE);
    // A condition set whose one condition offset is NULL.
    let conditions = with(&[1, 0, 0, 1, 0, 16, 0, 0], &[words(&[1, 0, 0])]);
    assert!(font(conditions).contains(&RULE));
    // A substitution table whose one alternate feature offset is NULL.
    let substitutions = with(&[1, 0, 0, 1, 0, 0, 0, 16], &[words(&[1, 0, 1, 0, 0, 0])]);
    assert!(font(substitutions).contains(&RULE));
}
