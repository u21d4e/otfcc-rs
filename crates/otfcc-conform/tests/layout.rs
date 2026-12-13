//! Rules of the common layout tables and of `GDEF`: each fails on a font
//! broken in the one way it names.
#![allow(clippy::unwrap_used)]

mod support;

use otfcc_conform::Outcome;
use support::*;

const NONE: [&str; 0] = [];

/// `header`, then an offset to each of `children`, then the children.
fn offsets(header: &[u16], children: &[Vec<u8>]) -> Vec<u8> {
    let mut at = 2 * (header.len() + children.len());
    let mut words_of = header.to_vec();
    for child in children {
        words_of.push(u16::try_from(at).unwrap());
        at += child.len();
    }
    let mut table = words(&words_of);
    table.extend(children.iter().flatten());
    table
}

/// A count, a record of a tag and an offset for each of `children`, then
/// the children: a ScriptList, a FeatureList or the records of a Script.
fn tagged(header: &[u16], children: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
    let mut table = words(header);
    table.extend(u16::try_from(children.len()).unwrap().to_be_bytes());
    let mut at = table.len() + 6 * children.len();
    for (tag, child) in children {
        table.extend(*tag);
        table.extend(u16::try_from(at).unwrap().to_be_bytes());
        at += child.len();
    }
    table.extend(children.iter().flat_map(|(_, child)| child));
    table
}

/// A LangSys table: lookupOrderOffset, requiredFeatureIndex, the indices.
fn lang_sys(order: u16, required: u16, features: &[u16]) -> Vec<u8> {
    let mut values = vec![order, required, u16::try_from(features.len()).unwrap()];
    values.extend(features);
    words(&values)
}

/// A Script table with a default LangSys, if any, and its other ones.
fn script(default: Option<Vec<u8>>, systems: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
    let Some(default) = default else {
        return tagged(&[0], systems);
    };
    let start = u16::try_from(4 + 6 * systems.len()).unwrap();
    let mut table = tagged(&[start], systems);
    for index in 0..systems.len() {
        let at = 4 + 6 * index + 4;
        let offset = u16_at(&table, at) + u16::try_from(default.len()).unwrap();
        put_u16(&mut table, at, offset);
    }
    table.splice(usize::from(start)..usize::from(start), default);
    table
}

fn feature(lookups: &[u16]) -> Vec<u8> {
    let mut values = vec![0, u16::try_from(lookups.len()).unwrap()];
    values.extend(lookups);
    words(&values)
}

/// A Lookup table with no subtable.
fn lookup(flag: u16, set: Option<u16>) -> Vec<u8> {
    let mut values = vec![1, flag, 0];
    values.extend(set);
    words(&values)
}

/// A `GSUB` or `GPOS` table of version 1.0.
fn layout(scripts: Vec<u8>, features: Vec<u8>, lookups: &[Vec<u8>]) -> Vec<u8> {
    let list = offsets(&[u16::try_from(lookups.len()).unwrap()], lookups);
    offsets(&[1, 0], &[scripts, features, list])
}

/// A table with the script `latn`, the features `kern` and `liga`, and two
/// lookups.
fn good_layout() -> Vec<u8> {
    layout(
        tagged(
            &[],
            &[
                (b"DFLT", script(Some(lang_sys(0, 0xFFFF, &[0])), &[])),
                (
                    b"latn",
                    script(
                        Some(lang_sys(0, 0, &[1])),
                        &[
                            (b"DEU ", lang_sys(0, 0xFFFF, &[0, 1])),
                            (b"TRK ", lang_sys(0, 1, &[])),
                        ],
                    ),
                ),
            ],
        ),
        tagged(
            &[],
            &[(b"kern", feature(&[0])), (b"liga", feature(&[1, 0]))],
        ),
        &[lookup(0, None), lookup(1, None)],
    )
}

fn coverage1(glyphs: &[u16]) -> Vec<u8> {
    let mut values = vec![1, u16::try_from(glyphs.len()).unwrap()];
    values.extend(glyphs);
    words(&values)
}

/// A Coverage or ClassDef table of format 2.
fn ranges(records: &[[u16; 3]]) -> Vec<u8> {
    let mut values = vec![2, u16::try_from(records.len()).unwrap()];
    values.extend(records.iter().flatten());
    words(&values)
}

fn attach_list(coverage: Vec<u8>, points: &[&[u16]]) -> Vec<u8> {
    let mut children = vec![coverage];
    children.extend(points.iter().map(|points| {
        let mut values = vec![u16::try_from(points.len()).unwrap()];
        values.extend(*points);
        words(&values)
    }));
    counted_after_first(children)
}

/// A LigCaretList table; each ligature is its caret value tables.
fn lig_caret_list(coverage: Vec<u8>, ligatures: &[&[Vec<u8>]]) -> Vec<u8> {
    let mut children = vec![coverage];
    children.extend(
        ligatures
            .iter()
            .map(|carets| offsets(&[u16::try_from(carets.len()).unwrap()], carets)),
    );
    counted_after_first(children)
}

/// An offset to the first child, a count of the others, an offset to each
/// of them, then the children.
fn counted_after_first(children: Vec<Vec<u8>>) -> Vec<u8> {
    let mut table = offsets(&[], &children);
    let count = u16::try_from(children.len() - 1).unwrap();
    table.splice(2..2, count.to_be_bytes());
    for index in 0..children.len() {
        let at = if index == 0 { 0 } else { 2 + 2 * index };
        let offset = u16_at(&table, at) + 2;
        put_u16(&mut table, at, offset);
    }
    table
}

fn mark_glyph_sets(sets: &[Vec<u8>]) -> Vec<u8> {
    let mut table = words(&[1, u16::try_from(sets.len()).unwrap()]);
    let mut at = 4 + 4 * sets.len();
    for set in sets {
        table.extend(u32::try_from(at).unwrap().to_be_bytes());
        at += set.len();
    }
    table.extend(sets.iter().flatten());
    table
}

/// The parts of a `GDEF` table, in the order of its header.
#[derive(Default)]
struct Gdef {
    glyph_classes: Option<Vec<u8>>,
    attach_list: Option<Vec<u8>>,
    lig_carets: Option<Vec<u8>>,
    mark_classes: Option<Vec<u8>>,
    mark_sets: Option<Vec<u8>>,
}

impl Gdef {
    /// Version 1.2 when there are mark glyph sets, and 1.0 otherwise.
    fn build(self) -> Vec<u8> {
        let mut parts = vec![
            self.glyph_classes,
            self.attach_list,
            self.lig_carets,
            self.mark_classes,
        ];
        let minor = if self.mark_sets.is_some() { 2 } else { 0 };
        if minor == 2 {
            parts.push(self.mark_sets);
        }
        let mut table = words(&[1, minor]);
        let mut at = 4 + 2 * parts.len();
        for part in &parts {
            let offset = if part.is_some() { at } else { 0 };
            table.extend(u16::try_from(offset).unwrap().to_be_bytes());
            at += part.as_ref().map_or(0, Vec::len);
        }
        table.extend(parts.into_iter().flatten().flatten());
        table
    }
}

/// A `GDEF` table with every part; the font has two glyphs.
fn good_gdef() -> Gdef {
    Gdef {
        glyph_classes: Some(ranges(&[[0, 0, 1], [1, 1, 3]])),
        attach_list: Some(attach_list(coverage1(&[0, 1]), &[&[1, 4], &[2]])),
        lig_carets: Some(lig_caret_list(
            ranges(&[[0, 1, 0]]),
            &[&[words(&[1, 100]), words(&[3, 200, 0])], &[words(&[2, 5])]],
        )),
        mark_classes: Some(words(&[1, 0, 2, 0, 1])),
        mark_sets: Some(mark_glyph_sets(&[coverage1(&[1])])),
    }
}

fn font_of(extra: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
    let mut tables = truetype();
    tables.extend(extra.iter().map(|(tag, table)| (**tag, table.clone())));
    truetype_font(tables)
}

/// What a font breaks whose `GSUB` is `table`, beside a good `GDEF`.
fn gsub(table: Vec<u8>) -> Vec<&'static str> {
    failures(&font_of(&[
        (b"GDEF", good_gdef().build()),
        (b"GSUB", table),
    ]))
}

fn gdef(table: Gdef) -> Vec<&'static str> {
    failures(&font_of(&[(b"GDEF", table.build())]))
}

/// `good_layout` with other lookups.
fn with_lookups(lookups: &[Vec<u8>]) -> Vec<u8> {
    layout(
        tagged(&[], &[]),
        tagged(&[], &[(b"kern", feature(&[0]))]),
        lookups,
    )
}

#[test]
fn good_layout_tables_pass() {
    let font = font_of(&[
        (b"GDEF", good_gdef().build()),
        (b"GPOS", good_layout()),
        (b"GSUB", good_layout()),
    ]);
    assert_eq!(failures(&font), NONE);
    for id in [
        "layout/script-records-sorted",
        "layout/lookup-flag-reserved",
        "layout/coverage-glyphs-sorted",
        "layout/class-ranges-sorted",
        "gdef/version",
        "gdef/caret-values-sorted",
    ] {
        assert_eq!(outcome(&font, id), Outcome::Pass, "{id}");
    }
}

#[test]
fn a_font_without_layout_tables_is_not_judged() {
    let font = truetype_font(truetype());
    for id in ["layout/script-records-sorted", "gdef/version"] {
        assert!(
            matches!(outcome(&font, id), Outcome::NotApplicable(_)),
            "{id}"
        );
    }
}

#[test]
fn a_gpos_table_is_checked_like_a_gsub_table() {
    let table = with_lookups(&[lookup(0x0020, None)]);
    assert_eq!(
        failures(&font_of(&[(b"GPOS", table)])),
        ["layout/lookup-flag-reserved"]
    );
}

#[test]
fn a_layout_table_that_ends_early_is_undecided() {
    let mut table = good_layout();
    table.truncate(20);
    let font = font_of(&[(b"GSUB", table)]);
    assert_eq!(failures(&font), NONE);
    assert!(matches!(
        outcome(&font, "layout/script-records-sorted"),
        Outcome::Undecided(_)
    ));
}

fn scripts(list: Vec<u8>) -> Vec<&'static str> {
    gsub(layout(
        list,
        tagged(&[], &[(b"kern", feature(&[0])), (b"liga", feature(&[0]))]),
        &[lookup(0, None)],
    ))
}

#[test]
fn script_records_out_of_order_fail() {
    let one = || script(Some(lang_sys(0, 0xFFFF, &[])), &[]);
    assert_eq!(
        scripts(tagged(&[], &[(b"latn", one()), (b"cyrl", one())])),
        ["layout/script-records-sorted"]
    );
}

#[test]
fn a_dflt_script_without_a_default_lang_sys_fails() {
    let systems = [(b"DEU ", lang_sys(0, 0xFFFF, &[]))];
    assert_eq!(
        scripts(tagged(&[], &[(b"DFLT", script(None, &systems))])),
        ["layout/dflt-default-lang-sys"]
    );
    assert_eq!(
        scripts(tagged(&[], &[(b"latn", script(None, &systems))])),
        NONE
    );
}

#[test]
fn lang_sys_records_out_of_order_fail() {
    let systems = [
        (b"TRK ", lang_sys(0, 0xFFFF, &[])),
        (b"DEU ", lang_sys(0, 0xFFFF, &[])),
    ];
    assert_eq!(
        scripts(tagged(&[], &[(b"latn", script(None, &systems))])),
        ["layout/lang-sys-records-sorted"]
    );
}

fn default_lang_sys(table: Vec<u8>) -> Vec<&'static str> {
    scripts(tagged(&[], &[(b"latn", script(Some(table), &[]))]))
}

#[test]
fn a_lookup_order_offset_fails() {
    assert_eq!(
        default_lang_sys(lang_sys(4, 0xFFFF, &[])),
        ["layout/lookup-order-reserved"]
    );
}

#[test]
fn a_required_feature_outside_the_feature_list_fails() {
    assert_eq!(default_lang_sys(lang_sys(0, 1, &[])), NONE);
    assert_eq!(
        default_lang_sys(lang_sys(0, 2, &[])),
        ["layout/required-feature-index"]
    );
}

#[test]
fn a_feature_index_outside_the_feature_list_fails() {
    assert_eq!(
        default_lang_sys(lang_sys(0, 0xFFFF, &[1, 2])),
        ["layout/feature-indices"]
    );
}

#[test]
fn feature_records_out_of_order_fail() {
    let features = tagged(&[], &[(b"liga", feature(&[0])), (b"kern", feature(&[0]))]);
    assert_eq!(
        gsub(layout(tagged(&[], &[]), features, &[lookup(0, None)])),
        ["layout/feature-records-sorted"]
    );
    let features = tagged(&[], &[(b"kern", feature(&[0])), (b"kern", feature(&[0]))]);
    assert_eq!(
        gsub(layout(tagged(&[], &[]), features, &[lookup(0, None)])),
        NONE
    );
}

#[test]
fn a_lookup_index_outside_the_lookup_list_fails() {
    let features = tagged(&[], &[(b"kern", feature(&[0, 1]))]);
    assert_eq!(
        gsub(layout(tagged(&[], &[]), features, &[lookup(0, None)])),
        ["layout/lookup-list-indices"]
    );
}

#[test]
fn a_reserved_lookup_flag_fails() {
    for flag in [0x0020, 0x0040, 0x0080] {
        assert_eq!(
            gsub(with_lookups(&[lookup(flag, None)])),
            ["layout/lookup-flag-reserved"]
        );
    }
}

#[test]
fn an_ignore_flag_without_glyph_classes_fails() {
    let table = || with_lookups(&[lookup(0x0008, None)]);
    assert_eq!(gsub(table()), NONE);
    assert_eq!(
        failures(&font_of(&[(b"GSUB", table())])),
        ["layout/ignore-flags-need-glyph-classes"]
    );
    let gdef = Gdef {
        glyph_classes: None,
        ..good_gdef()
    };
    assert_eq!(
        failures(&font_of(&[(b"GDEF", gdef.build()), (b"GSUB", table())])),
        ["layout/ignore-flags-need-glyph-classes"]
    );
}

#[test]
fn a_mark_attachment_filter_without_mark_classes_fails() {
    let table = || with_lookups(&[lookup(0x0100, None)]);
    assert_eq!(gsub(table()), NONE);
    let gdef = Gdef {
        mark_classes: None,
        ..good_gdef()
    };
    assert_eq!(
        failures(&font_of(&[(b"GDEF", gdef.build()), (b"GSUB", table())])),
        ["layout/mark-attachment-filter-needs-classes"]
    );
}

#[test]
fn a_mark_filtering_set_without_mark_glyph_sets_fails() {
    let table = || with_lookups(&[lookup(0x0010, Some(0))]);
    assert_eq!(gsub(table()), NONE);
    let gdef = Gdef {
        mark_sets: None,
        ..good_gdef()
    };
    assert_eq!(
        failures(&font_of(&[(b"GDEF", gdef.build()), (b"GSUB", table())])),
        ["layout/mark-filtering-set-needs-mark-glyph-sets"]
    );
}

#[test]
fn a_mark_filtering_set_outside_the_mark_glyph_sets_fails() {
    assert_eq!(
        gsub(with_lookups(&[lookup(0x0010, Some(1))])),
        ["layout/mark-filtering-set-index"]
    );
}

fn mark_set(coverage: Vec<u8>) -> Vec<&'static str> {
    gdef(Gdef {
        mark_sets: Some(mark_glyph_sets(&[coverage])),
        ..good_gdef()
    })
}

#[test]
fn a_coverage_format_other_than_1_and_2_fails() {
    assert_eq!(mark_set(words(&[3, 0])), ["layout/coverage-format"]);
}

#[test]
fn coverage_glyphs_out_of_order_fail() {
    assert_eq!(
        mark_set(coverage1(&[1, 0])),
        ["layout/coverage-glyphs-sorted"]
    );
    assert_eq!(
        mark_set(coverage1(&[1, 1])),
        ["layout/coverage-glyphs-sorted"]
    );
}

#[test]
fn coverage_ranges_out_of_order_or_overlapping_fail() {
    assert_eq!(mark_set(ranges(&[[0, 0, 0], [1, 1, 1]])), NONE);
    assert_eq!(
        mark_set(ranges(&[[1, 1, 0], [0, 0, 1]])),
        ["layout/coverage-ranges-sorted"]
    );
    assert_eq!(
        mark_set(ranges(&[[0, 1, 0], [1, 1, 2]])),
        ["layout/coverage-ranges-sorted"]
    );
}

#[test]
fn a_coverage_range_with_the_wrong_start_index_fails() {
    assert_eq!(
        mark_set(ranges(&[[0, 0, 0], [1, 1, 2]])),
        ["layout/coverage-start-index"]
    );
    assert_eq!(
        mark_set(ranges(&[[0, 0, 1]])),
        ["layout/coverage-start-index"]
    );
}

fn mark_classes(class_def: Vec<u8>) -> Vec<&'static str> {
    gdef(Gdef {
        mark_classes: Some(class_def),
        ..good_gdef()
    })
}

#[test]
fn a_class_def_format_other_than_1_and_2_fails() {
    assert_eq!(mark_classes(words(&[3, 0])), ["layout/class-def-format"]);
}

#[test]
fn class_ranges_out_of_order_fail() {
    assert_eq!(
        mark_classes(ranges(&[[1, 1, 1], [0, 0, 2]])),
        ["layout/class-ranges-sorted"]
    );
}

#[test]
fn overlapping_class_ranges_fail() {
    assert_eq!(
        mark_classes(ranges(&[[0, 1, 1], [1, 1, 2]])),
        ["layout/class-ranges-distinct"]
    );
}

#[test]
fn a_gdef_version_other_than_the_three_fails() {
    for (major, minor) in [(1, 1), (1, 4), (2, 0)] {
        let mut table = good_gdef().build();
        put_u16(&mut table, 0, major);
        put_u16(&mut table, 2, minor);
        let font = font_of(&[(b"GDEF", table)]);
        assert_eq!(failures(&font), ["gdef/version"], "{major}.{minor}");
    }
}

#[test]
fn a_glyph_class_above_4_fails() {
    let classes = |class| Gdef {
        glyph_classes: Some(ranges(&[[0, 1, class]])),
        ..good_gdef()
    };
    assert_eq!(gdef(classes(4)), NONE);
    assert_eq!(gdef(classes(5)), ["gdef/glyph-class-values"]);
}

#[test]
fn attach_points_that_do_not_match_the_coverage_fail() {
    assert_eq!(
        gdef(Gdef {
            attach_list: Some(attach_list(coverage1(&[0, 1]), &[&[1]])),
            ..good_gdef()
        }),
        ["gdef/attach-points-match-coverage"]
    );
}

#[test]
fn attach_points_out_of_order_fail() {
    assert_eq!(
        gdef(Gdef {
            attach_list: Some(attach_list(coverage1(&[0]), &[&[4, 1]])),
            ..good_gdef()
        }),
        ["gdef/attach-points-sorted"]
    );
}

fn carets(coverage: Vec<u8>, ligatures: &[&[Vec<u8>]]) -> Vec<&'static str> {
    gdef(Gdef {
        lig_carets: Some(lig_caret_list(coverage, ligatures)),
        ..good_gdef()
    })
}

#[test]
fn lig_glyphs_that_do_not_match_the_coverage_fail() {
    assert_eq!(
        carets(coverage1(&[0]), &[&[], &[]]),
        ["gdef/lig-glyphs-match-coverage"]
    );
}

#[test]
fn a_caret_value_format_other_than_the_three_fails() {
    assert_eq!(
        carets(coverage1(&[0]), &[&[words(&[4, 0])]]),
        ["gdef/caret-value-format"]
    );
}

#[test]
fn caret_values_out_of_order_fail() {
    let low = words(&[1, 100]);
    let high = words(&[3, 200, 0]);
    assert_eq!(
        carets(coverage1(&[0]), &[&[high.clone(), low.clone()]]),
        ["gdef/caret-values-sorted"]
    );
    let point = words(&[2, 0]);
    assert_eq!(carets(coverage1(&[0]), &[&[high, point, low]]), NONE);
}

#[test]
fn a_mark_glyph_sets_format_other_than_1_fails() {
    let mut sets = mark_glyph_sets(&[coverage1(&[1])]);
    put_u16(&mut sets, 0, 2);
    assert_eq!(
        gdef(Gdef {
            mark_sets: Some(sets),
            ..good_gdef()
        }),
        ["gdef/mark-glyph-sets-format"]
    );
}
