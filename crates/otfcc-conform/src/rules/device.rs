//! Rules of the chapter on the common layout table formats on the Device
//! and VariationIndex tables that `GPOS`, `GDEF` and `BASE` point to.
use std::collections::BTreeSet;

use super::gdef::Gdef;
use super::layout::{Table, section};
use crate::sfnt::Sfnt;
use crate::{Checked, Outcome, Requirement, Rule, Source};

const SECTION: Source = section("Device and VariationIndex tables");

const RESERVED: u16 = 0x7FFC;
const VARIATION_INDEX: u16 = 0x8000;

/// A Device or a VariationIndex table.
struct Device {
    place: String,
    /// The startSize and the endSize of a Device table, or the two
    /// indices of a VariationIndex table.
    start: u16,
    end: u16,
    format: u16,
    /// Whether a Device table has a bit set after its last delta value.
    padded: bool,
}

impl Device {
    /// Whether the table holds delta values.
    fn has_deltas(&self) -> bool {
        (1..=3).contains(&self.format)
    }

    fn read(table: &Table<'_>, at: usize) -> Result<Self, Outcome> {
        let mut device = Device {
            place: format!("the table at the offset {at} of '{}'", table.name()),
            start: table.u16(at)?,
            end: table.u16(at + 2)?,
            format: table.u16(at + 4)?,
            padded: false,
        };
        if device.has_deltas() && device.start <= device.end {
            let bits = (usize::from(device.end - device.start) + 1) << device.format;
            let unused = bits.div_ceil(16) * 16 - bits;
            if unused > 0 {
                let last = table.u16(at + 6 + 2 * (bits.div_ceil(16) - 1))?;
                device.padded = last & ((1 << unused) - 1) != 0;
            }
        }
        Ok(device)
    }
}

/// The Device and VariationIndex tables of the font.
fn find(font: &Sfnt<'_>) -> Result<Vec<Device>, Outcome> {
    let mut gpos = Vec::new();
    for (_, body) in super::gpos::bodies(font)?.into_iter().flatten() {
        gpos.extend(body.devices);
    }
    gpos.extend(super::attach::devices(font)?);
    let gdef = match Gdef::find(font)? {
        Some(gdef) => gdef.devices()?,
        None => Vec::new(),
    };
    let base = super::base::devices(font)?;
    let mut found = Vec::new();
    for (tag, offsets) in [(b"GPOS", gpos), (b"GDEF", gdef), (b"BASE", base)] {
        let offsets: BTreeSet<usize> = offsets.into_iter().collect();
        if let Some(table) = Table::find(font, tag)? {
            for at in offsets {
                found.push(Device::read(&table, at)?);
            }
        }
    }
    if found.is_empty() {
        return Err(Outcome::NotApplicable(
            "'GPOS', 'GDEF' and 'BASE' point to no Device or VariationIndex table".to_owned(),
        ));
    }
    Ok(found)
}

/// What `report` says of each Device and VariationIndex table.
fn each(font: &Sfnt<'_>, report: fn(&Device) -> Option<String>) -> Checked {
    Ok(find(font)?.iter().filter_map(report).collect())
}

pub(crate) const DELTA_FORMAT: Rule = Rule {
    id: "layout/device-delta-format",
    source: SECTION,
    requirement: Requirement::Defined,
    summary: "The deltaFormat of a Device table is 1, 2 or 3, and that of a VariationIndex table is 0x8000.",
    quote: "Format of deltaValue array data: 0x0001, 0x0002, or 0x0003.",
    check: |font| {
        each(font, |device| {
            let known = device.has_deltas() || device.format == VARIATION_INDEX;
            (device.format & RESERVED == 0 && !known).then(|| {
                format!(
                    "{} has the deltaFormat 0x{:04X}",
                    device.place, device.format
                )
            })
        })
    },
};

pub(crate) const DELTA_FORMAT_RESERVED: Rule = Rule {
    id: "layout/device-delta-format-reserved",
    source: SECTION,
    requirement: Requirement::Defined,
    summary: "The reserved bits of a deltaFormat are 0.",
    quote: "For future use — set to 0.",
    check: |font| {
        each(font, |device| {
            (device.format & RESERVED != 0).then(|| {
                format!(
                    "{} has the deltaFormat 0x{:04X}",
                    device.place, device.format
                )
            })
        })
    },
};

pub(crate) const SIZE_RANGE: Rule = Rule {
    id: "layout/device-size-range",
    source: SECTION,
    requirement: Requirement::Defined,
    summary: "The startSize of a Device table is not above its endSize.",
    quote: "Largest size to correct, in ppem.",
    check: |font| {
        each(font, |device| {
            (device.has_deltas() && device.start > device.end).then(|| {
                format!(
                    "{} has the startSize {} and the endSize {}",
                    device.place, device.start, device.end
                )
            })
        })
    },
};

pub(crate) const PADDING: Rule = Rule {
    id: "layout/device-padding",
    source: SECTION,
    requirement: Requirement::Defined,
    summary: "The bits after the last delta value of a Device table are 0.",
    quote: "If the number of delta values times the bit-size used for each value is not a multiple of 16, then remaining low-order bits of the last uint16 element are set to zero.",
    check: |font| {
        each(font, |device| {
            device
                .padded
                .then(|| format!("{} has a bit set after its last delta value", device.place))
        })
    },
};

pub(crate) const IN_VARIABLE_FONT: Rule = Rule {
    id: "layout/device-in-variable-font",
    source: SECTION,
    requirement: Requirement::Should,
    summary: "A variable font should have no Device table.",
    quote: "Device tables should only be used in non-variable fonts",
    check: |font| {
        let found = find(font)?;
        if !font.has(b"fvar") {
            return Ok(Vec::new());
        }
        Ok(found
            .iter()
            .filter(|device| device.has_deltas())
            .map(|device| {
                format!(
                    "{} is a Device table, and the font has 'fvar'",
                    device.place
                )
            })
            .collect())
    },
};

pub(crate) const VARIATION_INDEX_IN_STATIC_FONT: Rule = Rule {
    id: "layout/variation-index-in-static-font",
    source: SECTION,
    requirement: Requirement::Must,
    summary: "A font that is not variable must have no VariationIndex table.",
    quote: "VariationIndex tables can only be used in variable fonts.",
    check: |font| {
        let found = find(font)?;
        if font.has(b"fvar") {
            return Ok(Vec::new());
        }
        Ok(found
            .iter()
            .filter(|device| device.format == VARIATION_INDEX)
            .map(|device| {
                format!(
                    "{} is a VariationIndex table, and the font has no 'fvar'",
                    device.place
                )
            })
            .collect())
    },
};
