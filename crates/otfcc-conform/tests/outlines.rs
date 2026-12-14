//! The rule that compares the left side bearings of `hmtx` with the
//! outlines of the `CFF ` table's charstrings.
#![allow(clippy::unwrap_used)]

mod support;

use otfcc_conform::Outcome;
use support::*;

const RULE: &str = "hmtx/cff-lsb-matches-x-min";
const NONE: [&str; 0] = [];

const HSTEMHM: u8 = 18;
const HINTMASK: u8 = 19;
const RMOVETO: u8 = 21;
const HMOVETO: u8 = 22;
const RLINETO: u8 = 5;
const HLINETO: u8 = 6;
const VLINETO: u8 = 7;
const RRCURVETO: u8 = 8;
const CALLSUBR: u8 = 10;
const RETURN: u8 = 11;
const ENDCHAR: u8 = 14;
const HHCURVETO: u8 = 27;
const CALLGSUBR: u8 = 29;
const VHCURVETO: u8 = 30;
const HVCURVETO: u8 = 31;

/// The one-byte charstring operand for `value`.
fn n(value: i8) -> u8 {
    u8::try_from(i16::from(value) + 139).unwrap()
}

/// A font whose glyph 1 has `charstring` and the left side bearing `lsb`,
/// after `change` to the parts of its `CFF ` table.
fn font_with(charstring: &[u8], lsb: i16, change: impl FnOnce(&mut CffParts)) -> Vec<u8> {
    let mut parts = CffParts {
        charstrings: Some(vec![vec![ENDCHAR], charstring.to_vec()]),
        ..CffParts::plain()
    };
    change(&mut parts);
    let mut tables = opentype_cff();
    *table(&mut tables, b"CFF ") = parts.build();
    put_u16(table(&mut tables, b"hmtx"), 6, lsb.cast_unsigned());
    cff_font(tables)
}

fn breaks(charstring: &[u8], lsb: i16) -> Vec<&'static str> {
    failures(&font_with(charstring, lsb, |_| ()))
}

#[test]
fn a_left_side_bearing_at_the_leftmost_point_of_the_lines_passes() {
    let square = [
        n(10),
        n(20),
        RMOVETO,
        n(30),
        n(0),
        n(0),
        n(40),
        RLINETO,
        ENDCHAR,
    ];
    assert_eq!(breaks(&square, 10), NONE);
    assert_eq!(breaks(&square, 0), [RULE]);
    assert_eq!(breaks(&square, 11), [RULE]);
}

#[test]
fn the_width_before_the_first_operator_is_not_a_coordinate() {
    let glyph = [n(50), n(10), HMOVETO, n(30), n(5), HLINETO, ENDCHAR];
    assert_eq!(breaks(&glyph, 10), NONE);
    assert_eq!(breaks(&glyph, 50), [RULE]);
    let hinted = [
        n(50),
        n(1),
        n(2),
        HSTEMHM,
        n(10),
        n(0),
        RMOVETO,
        n(30),
        n(5),
        HLINETO,
        ENDCHAR,
    ];
    assert_eq!(breaks(&hinted, 10), NONE);
}

#[test]
fn lines_that_alternate_move_one_coordinate_each() {
    let horizontal_first = [n(10), n(0), RMOVETO, n(-20), n(5), n(-7), HLINETO, ENDCHAR];
    assert_eq!(breaks(&horizontal_first, -17), NONE);
    let vertical_first = [n(10), n(0), RMOVETO, n(5), n(-20), n(-7), VLINETO, ENDCHAR];
    assert_eq!(breaks(&vertical_first, -10), NONE);
}

#[test]
fn a_curve_reaches_as_far_as_its_extreme_and_not_its_control_points() {
    let bulge = [
        n(10),
        n(0),
        RMOVETO,
        n(-20),
        n(10),
        n(0),
        n(10),
        n(20),
        n(10),
        RRCURVETO,
        ENDCHAR,
    ];
    assert_eq!(breaks(&bulge, -5), NONE);
    assert_eq!(breaks(&bulge, -10), [RULE]);
}

#[test]
fn curves_with_implied_tangents_are_followed() {
    // Horizontal start to (-20, 0), control by (0, 10), vertical end.
    let hv = [
        n(10),
        n(0),
        RMOVETO,
        n(-20),
        n(0),
        n(10),
        n(10),
        HVCURVETO,
        ENDCHAR,
    ];
    assert_eq!(breaks(&hv, -10), NONE);
    // Vertical start, horizontal end 30 to the left.
    let vh = [
        n(10),
        n(0),
        RMOVETO,
        n(10),
        n(0),
        n(10),
        n(-30),
        VHCURVETO,
        ENDCHAR,
    ];
    assert_eq!(breaks(&vh, -20), NONE);
    let hh = [
        n(10),
        n(0),
        RMOVETO,
        n(-8),
        n(-8),
        n(5),
        n(-8),
        HHCURVETO,
        ENDCHAR,
    ];
    assert_eq!(breaks(&hh, -14), NONE);
}

#[test]
fn the_bytes_of_a_hint_mask_are_not_operators() {
    let masked = [
        n(1),
        n(2),
        HSTEMHM,
        n(3),
        n(4),
        HINTMASK,
        RMOVETO,
        n(10),
        n(0),
        RMOVETO,
        n(30),
        HLINETO,
        ENDCHAR,
    ];
    assert_eq!(breaks(&masked, 10), NONE);
    assert_eq!(breaks(&masked, 0), [RULE]);
}

#[test]
fn subroutines_are_followed_by_their_biased_numbers() {
    let line = vec![n(-30), n(0), RLINETO, RETURN];
    let calls_local = [n(10), n(0), RMOVETO, n(-107), CALLSUBR, ENDCHAR];
    let local = |parts: &mut CffParts| {
        parts.private = Some(vec![n(2), 19]);
        parts.local_subrs = Some(vec![line.clone()]);
    };
    assert_eq!(failures(&font_with(&calls_local, -20, local)), NONE);
    assert_eq!(failures(&font_with(&calls_local, 10, local)), [RULE]);
    let calls_global = [n(10), n(0), RMOVETO, n(-106), CALLGSUBR, ENDCHAR];
    let global = |parts: &mut CffParts| {
        parts.global_subrs = vec![vec![RETURN], line.clone()];
    };
    assert_eq!(failures(&font_with(&calls_global, -20, global)), NONE);
    assert_eq!(failures(&font_with(&calls_global, 10, global)), [RULE]);
}

#[test]
fn a_cid_keyed_font_takes_subroutines_from_the_glyph_s_font_dict() {
    let calls = [n(10), n(0), RMOVETO, n(-107), CALLSUBR, ENDCHAR];
    let cid = |parts: &mut CffParts| {
        let charstrings = parts.charstrings.take();
        *parts = CffParts {
            charstrings,
            local_subrs: Some(vec![vec![n(-30), n(0), RLINETO, RETURN]]),
            ..CffParts::cid()
        };
        parts.cid.as_mut().unwrap().privates = vec![Some(vec![n(2), 19])];
    };
    assert_eq!(failures(&font_with(&calls, -20, cid)), NONE);
    assert_eq!(failures(&font_with(&calls, 10, cid)), [RULE]);
}

#[test]
fn a_fractional_x_min_allows_the_integers_on_either_side() {
    // 10.5 as a 16.16 fixed number.
    let glyph = [
        255,
        0,
        10,
        0x80,
        0,
        n(0),
        RMOVETO,
        n(30),
        n(5),
        HLINETO,
        ENDCHAR,
    ];
    assert_eq!(breaks(&glyph, 10), NONE);
    assert_eq!(breaks(&glyph, 11), NONE);
    assert_eq!(breaks(&glyph, 12), [RULE]);
    assert_eq!(breaks(&glyph, 9), [RULE]);
}

#[test]
fn a_glyph_without_an_outline_is_not_compared() {
    assert_eq!(breaks(&[ENDCHAR], 7), NONE);
    assert_eq!(breaks(&[n(10), n(0), RMOVETO, ENDCHAR], 7), NONE);
}

#[test]
fn a_charstring_the_rule_cannot_follow_is_not_judged() {
    for charstring in [
        vec![n(10), n(0), RMOVETO, n(1), n(2), 12, 10, HLINETO, ENDCHAR],
        vec![n(10), n(0), RMOVETO, n(5), CALLSUBR, ENDCHAR],
        vec![n(10), n(0), RMOVETO, n(5), RLINETO, ENDCHAR],
        vec![n(10), n(0), RMOVETO, n(30), HLINETO, 28, 0],
    ] {
        let font = font_with(&charstring, 0, |_| ());
        assert!(
            matches!(outcome(&font, RULE), Outcome::Undecided(_)),
            "{charstring:?}"
        );
    }
}

#[test]
fn a_font_without_a_cff_table_is_not_compared() {
    assert!(matches!(
        outcome(&truetype_font(truetype()), RULE),
        Outcome::NotApplicable(_)
    ));
}
