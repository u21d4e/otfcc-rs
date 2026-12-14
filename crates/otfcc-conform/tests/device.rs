//! Rules on the Device and VariationIndex tables of `GPOS`, `GDEF` and
//! `BASE`: each fails on a font broken in the one way it names.
#![allow(clippy::unwrap_used)]

mod support;

use otfcc_conform::Outcome;
use support::*;

const NONE: [&str; 0] = [];

fn count(length: usize) -> u16 {
    u16::try_from(length).unwrap()
}

/// `table` with `tail` after it, and the offset of the tail at `field`.
fn with(mut table: Vec<u8>, field: usize, tail: &[u8]) -> Vec<u8> {
    let at = count(table.len());
    put_u16(&mut table, field, at);
    table.extend(tail);
    table
}

/// A Device table for the sizes 10 to 12: three deltas of 2 bits.
fn good() -> Vec<u8> {
    words(&[10, 12, 1, 0b0110_1100_0000_0000])
}

fn variation_index() -> Vec<u8> {
    words(&[0, 1, 0x8000])
}

fn gpos(kind: u16, subtable: Vec<u8>) -> (&'static [u8; 4], Vec<u8>) {
    let table = layout(
        tagged(&[], &[]),
        tagged(&[], &[(b"kern", feature(&[0]))]),
        &[lookup_of(kind, &[subtable])],
    );
    (b"GPOS", table)
}

/// A SinglePosFormat1 subtable with `device` for the horizontal placement.
fn single(device: &[u8]) -> (&'static [u8; 4], Vec<u8>) {
    let subtable = with(words(&[1, 0, 0x0011, 5, 0]), 2, &coverage1(&[0]));
    gpos(1, with(subtable, 8, device))
}

/// What a font breaks whose `GPOS` has `device`.
fn broken(device: &[u8]) -> Vec<&'static str> {
    failures(&font_of(&[single(device)]))
}

/// A variable font with `extra`.
fn variable(extra: (&[u8; 4], Vec<u8>)) -> Vec<u8> {
    let mut tables = truetype();
    tables.extend([(*b"fvar", vec![0; 16]), (*b"STAT", vec![0; 20])]);
    tables.push((*extra.0, extra.1));
    put_u16(table(&mut tables, b"head"), 16, 2);
    let os2 = table(&mut tables, b"OS/2");
    set_os2_version(os2, 4);
    put_u16(os2, 62, 0x00C0);
    truetype_font(tables)
}

const IDS: [&str; 6] = [
    "layout/device-delta-format",
    "layout/device-delta-format-reserved",
    "layout/device-size-range",
    "layout/device-padding",
    "layout/device-in-variable-font",
    "layout/variation-index-in-static-font",
];

#[test]
fn good_tables_pass() {
    for device in [
        good(),
        words(&[10, 13, 2, 0x123F]),
        words(&[10, 11, 3, 0x01FF]),
        words(&[10, 17, 1, 0xFFFF]),
        words(&[10, 18, 1, 0xFFFF, 0xC000]),
    ] {
        let font = font_of(&[single(&device)]);
        assert_eq!(failures(&font), NONE);
        for id in IDS {
            assert_eq!(outcome(&font, id), Outcome::Pass, "{id}");
        }
    }
    assert_eq!(failures(&variable(single(&variation_index()))), NONE);
}

#[test]
fn a_font_without_a_device_table_is_not_judged() {
    let none = gpos(1, with(words(&[1, 0, 0x0001, 5]), 2, &coverage1(&[0])));
    let null = single(&[]);
    let mut null = null.1;
    let end = null.len();
    assert_eq!(u16_at(&null, end - 12), 0x0011);
    put_u16(&mut null, end - 8, 0);
    for font in [
        truetype_font(truetype()),
        font_of(&[none]),
        font_of(&[(b"GPOS", null)]),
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
fn a_delta_format_that_is_not_defined_fails() {
    for format in [0, 0x8001] {
        assert_eq!(
            broken(&words(&[10, 12, format, 0])),
            ["layout/device-delta-format"]
        );
    }
}

#[test]
fn a_reserved_bit_of_the_delta_format_fails() {
    for format in [0x0004, 0x4001, 0x8010] {
        assert_eq!(
            broken(&words(&[10, 12, format, 0])),
            ["layout/device-delta-format-reserved"]
        );
    }
}

#[test]
fn a_start_size_above_the_end_size_fails() {
    assert_eq!(
        broken(&words(&[12, 10, 1, 0])),
        ["layout/device-size-range"]
    );
}

#[test]
fn bits_set_after_the_last_delta_fail() {
    for device in [
        words(&[10, 12, 1, 0b0110_1100_0000_0001]),
        words(&[10, 12, 2, 0x1231]),
        words(&[10, 10, 3, 0x0101]),
        words(&[10, 18, 1, 0xFFFF, 0xC001]),
    ] {
        assert_eq!(broken(&device), ["layout/device-padding"]);
    }
}

#[test]
fn a_device_table_in_a_variable_font_fails() {
    assert_eq!(
        failures(&variable(single(&good()))),
        ["layout/device-in-variable-font"]
    );
}

#[test]
fn a_variation_index_table_in_a_static_font_fails() {
    assert_eq!(
        broken(&variation_index()),
        ["layout/variation-index-in-static-font"]
    );
}

const BAD: [u16; 4] = [12, 10, 1, 0];

#[test]
fn the_device_tables_of_pair_adjustments_are_read() {
    let coverage = coverage1(&[0]);
    let set = with(words(&[1, 1, 5, 0]), 6, &words(&BAD));
    let first = with(
        with(words(&[1, 0, 0, 0x0011, 1, 0]), 2, &coverage),
        10,
        &set,
    );
    let class_def = words(&[2, 0]);
    let classes = with(words(&[2, 0, 0x0011, 0, 0, 0, 1, 1, 5, 0]), 2, &coverage);
    let classes = with(with(classes, 8, &class_def), 10, &class_def);
    let second = with(classes, 18, &words(&BAD));
    for subtable in [first, second] {
        assert_eq!(
            failures(&font_of(&[gpos(2, subtable)])),
            ["layout/device-size-range"]
        );
    }
}

#[test]
fn the_device_tables_of_anchors_are_read() {
    for field in [6, 8] {
        let anchor = with(words(&[3, 10, 20, 0, 0]), field, &words(&BAD));
        let cursive = with(words(&[1, 0, 1, 0, 0]), 2, &coverage1(&[0]));
        assert_eq!(
            failures(&font_of(&[gpos(3, with(cursive, 6, &anchor))])),
            ["layout/device-size-range"]
        );
    }
}

#[test]
fn the_device_tables_of_caret_values_are_read() {
    let caret = with(words(&[3, 10, 0]), 4, &words(&BAD));
    let ligature = with(words(&[1, 0]), 2, &caret);
    let list = with(words(&[0, 1, 0]), 4, &ligature);
    let list = with(list, 0, &coverage1(&[0]));
    let gdef = with(words(&[1, 0, 0, 0, 0, 0]), 8, &list);
    assert_eq!(
        failures(&font_of(&[(b"GDEF", gdef)])),
        ["layout/device-size-range"]
    );
}

#[test]
fn the_device_tables_of_base_coords_are_read() {
    let coord = with(words(&[3, 10, 0]), 4, &words(&BAD));
    let values = with(words(&[0, 1, 0]), 4, &coord);
    let script = with(words(&[0, 0, 0]), 0, &values);
    let scripts = tagged(&[], &[(b"latn", script)]);
    let mut tags = words(&[1]);
    tags.extend(b"romn");
    let axis = with(with(words(&[0, 0]), 0, &tags), 2, &scripts);
    let base = with(words(&[1, 0, 0, 0]), 4, &axis);
    assert_eq!(
        failures(&font_of(&[(b"BASE", base)])),
        ["layout/device-size-range"]
    );
}
