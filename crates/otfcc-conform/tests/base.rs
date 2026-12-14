//! Rules of the `BASE` chapter: each fails on a font broken in the one way
//! it names.
#![allow(clippy::unwrap_used)]

mod support;

use otfcc_conform::Outcome;
use support::*;

const NONE: [&str; 0] = [];

fn count(length: usize) -> u16 {
    u16::try_from(length).unwrap()
}

/// `header`, with each word that is `CHILD` replaced by the offset of the
/// next of `children`, then the children.
const CHILD: u16 = 0xFFFF;

fn parent(header: &[u8], children: &[Vec<u8>]) -> Vec<u8> {
    let mut table = header.to_vec();
    let mut children = children.iter();
    for at in (0..header.len()).step_by(2) {
        if u16_at(header, at) == CHILD {
            let offset = count(table.len());
            put_u16(&mut table, at, offset);
            table.extend(children.next().unwrap());
        }
    }
    assert!(children.next().is_none());
    table
}

fn coord(format: u16) -> Vec<u8> {
    match format {
        2 => words(&[2, 10, 0, 0]),
        3 => words(&[3, 10, 0]),
        _ => words(&[format, 10]),
    }
}

/// A BaseValues table.
fn values(default: u16, coords: &[Vec<u8>]) -> Vec<u8> {
    offsets(&[default, count(coords.len())], coords)
}

/// A MinMax table with a FeatMinMax record of each of `features`.
fn min_max(features: &[&[u8; 4]]) -> Vec<u8> {
    let mut header = words(&[CHILD, 0, count(features.len())]);
    for feature in features {
        header.extend(*feature);
        header.extend(words(&[0, 0]));
    }
    parent(&header, &[coord(1)])
}

/// A BaseScript table.
fn script(values: Option<Vec<u8>>, systems: &[&[u8; 4]]) -> Vec<u8> {
    let mut header = words(&[
        if values.is_some() { CHILD } else { 0 },
        CHILD,
        count(systems.len()),
    ]);
    let mut children: Vec<Vec<u8>> = values.into_iter().collect();
    children.push(min_max(&[b"kern"]));
    for system in systems {
        header.extend(*system);
        header.extend(words(&[CHILD]));
        children.push(min_max(&[]));
    }
    parent(&header, &children)
}

fn tag_list(tags: &[&[u8; 4]]) -> Vec<u8> {
    let mut list = words(&[count(tags.len())]);
    list.extend(tags.iter().copied().flatten());
    list
}

fn axis(tags: Option<Vec<u8>>, scripts: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
    let header = words(&[if tags.is_some() { CHILD } else { 0 }, CHILD]);
    let mut children: Vec<Vec<u8>> = tags.into_iter().collect();
    children.push(tagged(&[], scripts));
    parent(&header, &children)
}

fn base(horizontal: Vec<u8>) -> Vec<u8> {
    parent(&words(&[1, 0, CHILD, 0]), &[horizontal])
}

/// A font with `base` and a `GSUB` table that has the scripts 'cyrl' and
/// 'latn' and the features 'kern' and 'liga'.
fn font(base: Vec<u8>) -> Vec<u8> {
    let script = || words(&[4, 0, 0, 0xFFFF, 0]);
    let gsub = layout(
        tagged(&[], &[(b"cyrl", script()), (b"latn", script())]),
        tagged(&[], &[(b"kern", feature(&[])), (b"liga", feature(&[]))]),
        &[],
    );
    font_of(&[(b"BASE", base), (b"GSUB", gsub)])
}

fn two() -> Option<Vec<u8>> {
    Some(tag_list(&[b"hang", b"romn"]))
}

fn good_values() -> Option<Vec<u8>> {
    Some(values(1, &[coord(1), coord(2)]))
}

fn good_script() -> Vec<u8> {
    script(good_values(), &[b"DEU ", b"TRK "])
}

/// What a font breaks whose horizontal Axis table has `tags` and the
/// script 'latn'.
fn latin(tags: Option<Vec<u8>>, script: Vec<u8>) -> Vec<&'static str> {
    failures(&font(base(axis(tags, &[(b"latn", script)]))))
}

const IDS: [&str; 13] = [
    "base/version",
    "base/baseline-tags-sorted",
    "base/script-records-sorted",
    "base/script-offset",
    "base/script-tag",
    "base/lang-sys-records-sorted",
    "base/base-values-present",
    "base/default-baseline-index",
    "base/coord-count",
    "base/feat-min-max-sorted",
    "base/feature-tag",
    "base/coord-format",
    "base/reference-glyph",
];

#[test]
fn a_good_table_passes() {
    let scripts = [(b"cyrl", good_script()), (b"latn", good_script())];
    let mut table = parent(
        &words(&[1, 1, CHILD, CHILD, 0, 0]),
        &[axis(two(), &scripts), axis(None, &scripts)],
    );
    let font_of = font(table.clone());
    assert_eq!(failures(&font_of), NONE);
    for id in IDS {
        assert_eq!(outcome(&font_of, id), Outcome::Pass, "{id}");
    }
    put_u16(&mut table, 2, 0);
    assert_eq!(failures(&font(table)), NONE);
}

#[test]
fn a_font_without_base_is_not_judged() {
    let font = truetype_font(truetype());
    for id in IDS {
        assert!(
            matches!(outcome(&font, id), Outcome::NotApplicable(_)),
            "{id}"
        );
    }
}

#[test]
fn a_version_other_than_1_0_and_1_1_fails() {
    let good = || base(axis(two(), &[(b"latn", good_script())]));
    for (at, value) in [(0, 2), (2, 2)] {
        let mut table = good();
        put_u16(&mut table, at, value);
        assert_eq!(failures(&font(table)), ["base/version"]);
    }
}

#[test]
fn baseline_tags_out_of_order_fail() {
    let tags = Some(tag_list(&[b"romn", b"hang"]));
    assert_eq!(latin(tags, good_script()), ["base/baseline-tags-sorted"]);
}

#[test]
fn script_records_out_of_order_fail() {
    let scripts = [(b"latn", good_script()), (b"cyrl", good_script())];
    assert_eq!(
        failures(&font(base(axis(two(), &scripts)))),
        ["base/script-records-sorted"]
    );
}

#[test]
fn a_script_record_without_a_script_table_fails() {
    let mut table = base(axis(two(), &[(b"latn", good_script())]));
    let list = table.len() - good_script().len() - 8;
    assert_eq!(&table[list + 2..list + 6], b"latn");
    put_u16(&mut table, list + 6, 0);
    assert_eq!(
        failures(&font(table)),
        ["otff/offset-not-null", "base/script-offset"]
    );
}

#[test]
fn a_script_tag_that_no_layout_table_has_fails() {
    let scripts = [(b"grek", good_script())];
    assert_eq!(
        failures(&font(base(axis(two(), &scripts)))),
        ["base/script-tag"]
    );
}

#[test]
fn a_script_tag_is_not_judged_without_a_layout_table() {
    let table = base(axis(two(), &[(b"latn", good_script())]));
    let font = font_of(&[(b"BASE", table)]);
    for id in ["base/script-tag", "base/feature-tag"] {
        assert!(
            matches!(outcome(&font, id), Outcome::NotApplicable(_)),
            "{id}"
        );
    }
    assert_eq!(failures(&font), NONE);
}

#[test]
fn lang_sys_records_out_of_order_fail() {
    assert_eq!(
        latin(two(), script(good_values(), &[b"TRK ", b"DEU "])),
        ["base/lang-sys-records-sorted"]
    );
}

#[test]
fn a_script_without_base_values_fails_when_the_axis_has_baseline_tags() {
    assert_eq!(
        latin(two(), script(None, &[])),
        ["base/base-values-present"]
    );
    assert_eq!(latin(None, script(None, &[])), NONE);
    assert_eq!(latin(Some(tag_list(&[])), script(None, &[])), NONE);
}

#[test]
fn a_default_baseline_index_beyond_the_tags_fails() {
    let values = Some(values(2, &[coord(1), coord(1)]));
    assert_eq!(
        latin(two(), script(values, &[])),
        ["base/default-baseline-index"]
    );
}

#[test]
fn a_base_coord_count_other_than_the_tag_count_fails() {
    for coords in [vec![coord(1)], vec![coord(1), coord(1), coord(1)]] {
        let values = Some(values(0, &coords));
        assert_eq!(latin(two(), script(values, &[])), ["base/coord-count"]);
    }
}

/// A BaseScript table whose default MinMax table has `features`.
fn featured(features: &[&[u8; 4]]) -> Vec<u8> {
    parent(
        &words(&[CHILD, CHILD, 0]),
        &[good_values().unwrap(), min_max(features)],
    )
}

#[test]
fn feat_min_max_records_out_of_order_fail() {
    assert_eq!(
        latin(two(), featured(&[b"liga", b"kern"])),
        ["base/feat-min-max-sorted"]
    );
}

#[test]
fn a_feature_tag_that_no_layout_table_has_fails() {
    assert_eq!(
        latin(two(), featured(&[b"kern", b"smcp"])),
        ["base/feature-tag"]
    );
}

#[test]
fn a_base_coord_format_other_than_1_to_3_fails() {
    for format in [0, 4] {
        let values = Some(values(0, &[coord(1), coord(format)]));
        assert_eq!(latin(two(), script(values, &[])), ["base/coord-format"]);
    }
    let values = Some(values(0, &[coord(3), coord(2)]));
    assert_eq!(latin(two(), script(values, &[])), NONE);
}

#[test]
fn a_reference_glyph_the_font_does_not_have_fails() {
    let mut coord = coord(2);
    put_u16(&mut coord, 4, 0xFFF0);
    let values = Some(values(0, &[coord, self::coord(1)]));
    assert_eq!(latin(two(), script(values, &[])), ["base/reference-glyph"]);
}

#[test]
fn the_vertical_axis_is_read() {
    let scripts = [(b"latn", good_script()), (b"cyrl", good_script())];
    let table = parent(&words(&[1, 0, 0, CHILD]), &[axis(two(), &scripts)]);
    assert_eq!(failures(&font(table)), ["base/script-records-sorted"]);
}
