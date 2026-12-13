//! Rules of the formats the contextual lookups of `GSUB` and `GPOS` share:
//! the sequence context and the chained sequence context subtables.
use super::layout::{ClassDef, Coverage, Layout, Table, section};
use crate::sfnt::Sfnt;
use crate::{Checked, Outcome, Requirement, Rule};

/// The lookup types of a table that are contextual, chained contextual
/// and an extension.
const KINDS: [(&[u8; 4], [u16; 3]); 2] = [(b"GSUB", [5, 6, 7]), (b"GPOS", [7, 8, 9])];

/// A SequenceRule or ChainedSequenceRule table, or the one rule of a
/// subtable of format 3.
struct Sequence {
    /// The number of glyphs in the input sequence.
    glyphs: u16,
    /// The sequenceIndex and the lookupListIndex of each record.
    records: Vec<[u16; 2]>,
}

/// A contextual subtable.
pub(crate) struct Context {
    pub place: String,
    chained: bool,
    format: u16,
    /// How many lookups the table of the subtable has.
    lookups: usize,
    /// The Coverage table of the first glyphs or, for format 3, those of
    /// every position.
    pub coverages: Vec<Coverage>,
    /// For format 2, the ClassDef tables. Fonts leave out the one of a
    /// sequence no rule uses, with an offset of 0.
    pub class_defs: Vec<ClassDef>,
    /// For the formats 1 and 2, the number of rule sets.
    sets: Option<usize>,
    sequences: Vec<Sequence>,
}

struct Reader<'a> {
    table: Table<'a>,
    chained: bool,
}

impl Reader<'_> {
    /// `count` sequence lookup records at `at`.
    fn records(&self, at: usize, count: u16) -> Result<Vec<[u16; 2]>, Outcome> {
        (0..usize::from(count))
            .map(|index| {
                let at = at + 4 * index;
                Ok([self.table.u16(at)?, self.table.u16(at + 2)?])
            })
            .collect()
    }

    /// The rule at `at`: of glyph IDs for format 1, of classes for format 2.
    fn rule(&self, at: usize) -> Result<Sequence, Outcome> {
        let table = &self.table;
        if !self.chained {
            let glyphs = table.u16(at)?;
            let input = usize::from(glyphs.saturating_sub(1));
            let records = self.records(at + 4 + 2 * input, table.u16(at + 2)?)?;
            return Ok(Sequence { glyphs, records });
        }
        let input = at + 2 + 2 * usize::from(table.u16(at)?);
        let glyphs = table.u16(input)?;
        let lookahead = input + 2 + 2 * usize::from(glyphs.saturating_sub(1));
        let count = lookahead + 2 + 2 * usize::from(table.u16(lookahead)?);
        let records = self.records(count + 2, table.u16(count)?)?;
        Ok(Sequence { glyphs, records })
    }

    /// The rules of the rule sets whose `count` offsets start at `at`, in
    /// the subtable at `subtable`. An offset of 0 is a set the subtable
    /// does not have.
    fn sets(&self, subtable: usize, at: usize, count: u16) -> Result<Vec<Sequence>, Outcome> {
        let mut sequences = Vec::new();
        for offset in self.table.u16s(at, count)? {
            if offset == 0 {
                continue;
            }
            let set = subtable + usize::from(offset);
            for rule in self.table.u16s(set + 2, self.table.u16(set)?)? {
                sequences.push(self.rule(set + usize::from(rule))?);
            }
        }
        Ok(sequences)
    }

    /// The Coverage tables whose count is at `at`, and where the field
    /// after their offsets is.
    fn coverages(
        &self,
        subtable: usize,
        at: usize,
        into: &mut Vec<Coverage>,
    ) -> Result<usize, Outcome> {
        let offsets = self.table.u16s(at + 2, self.table.u16(at)?)?;
        let next = at + 2 + 2 * offsets.len();
        for offset in offsets {
            into.push(Coverage::read(&self.table, subtable + usize::from(offset))?);
        }
        Ok(next)
    }

    fn read(&self, at: usize, place: String, lookups: usize) -> Result<Context, Outcome> {
        let table = &self.table;
        let mut context = Context {
            place,
            chained: self.chained,
            format: table.u16(at)?,
            lookups,
            coverages: Vec::new(),
            class_defs: Vec::new(),
            sets: None,
            sequences: Vec::new(),
        };
        match context.format {
            1 | 2 => {
                let coverage = Coverage::read(table, at + table.offset(at + 2)?)?;
                context.coverages.push(coverage);
                let class_defs = match (context.format, self.chained) {
                    (1, _) => 0,
                    (_, false) => 1,
                    (_, true) => 3,
                };
                for index in 0..class_defs {
                    let offset = table.offset(at + 4 + 2 * index)?;
                    if offset != 0 {
                        context.class_defs.push(ClassDef::read(table, at + offset)?);
                    }
                }
                let count_at = at + 4 + 2 * class_defs;
                let count = table.u16(count_at)?;
                context.sets = Some(usize::from(count));
                context.sequences = self.sets(at, count_at + 2, count)?;
            }
            3 if self.chained => {
                let input = self.coverages(at, at + 2, &mut context.coverages)?;
                let glyphs = table.u16(input)?;
                let lookahead = self.coverages(at, input, &mut context.coverages)?;
                let count = self.coverages(at, lookahead, &mut context.coverages)?;
                let records = self.records(count + 2, table.u16(count)?)?;
                context.sequences.push(Sequence { glyphs, records });
            }
            3 => {
                let glyphs = table.u16(at + 2)?;
                for offset in table.u16s(at + 6, glyphs)? {
                    let coverage = Coverage::read(table, at + usize::from(offset))?;
                    context.coverages.push(coverage);
                }
                let records = self.records(at + 6 + 2 * usize::from(glyphs), table.u16(at + 4)?)?;
                context.sequences.push(Sequence { glyphs, records });
            }
            _ => {}
        }
        Ok(context)
    }
}

/// The contextual subtables of `GSUB` and `GPOS`, if the font has either
/// table.
pub(crate) fn find(font: &Sfnt<'_>) -> Result<Option<Vec<Context>>, Outcome> {
    let mut found = None;
    for (tag, [plain, chained, extension]) in KINDS {
        let Some(table) = Table::find(font, tag)? else {
            continue;
        };
        let contexts = found.get_or_insert_with(Vec::new);
        let layout = Layout::read(&table)?;
        for (index, lookup) in layout.lookups.iter().enumerate() {
            for (number, &at) in lookup.subtables.iter().enumerate() {
                let (kind, at) = if lookup.kind == extension {
                    let ((format, kind), target) = table.extension(at)?;
                    if format != 1 {
                        continue;
                    }
                    (kind, target)
                } else {
                    (lookup.kind, at)
                };
                if kind == plain || kind == chained {
                    let reader = Reader {
                        table,
                        chained: kind == chained,
                    };
                    let place = format!("subtable {number} of the {} lookup {index}", layout.name);
                    contexts.push(reader.read(at, place, layout.lookups.len())?);
                }
            }
        }
    }
    Ok(found)
}

/// What `report` says of each contextual subtable.
fn each(font: &Sfnt<'_>, report: fn(&Context) -> Vec<String>) -> Checked {
    let Some(contexts) = find(font)? else {
        return Err(Outcome::NotApplicable(
            "the font has neither a 'GSUB' nor a 'GPOS' table".to_owned(),
        ));
    };
    Ok(contexts.iter().flat_map(report).collect())
}

pub(crate) const CONTEXT_FORMAT: Rule = Rule {
    id: "layout/context-format",
    source: section("Common formats for contextual lookup subtables"),
    requirement: Requirement::Defined,
    summary: "The format of a contextual subtable is 1, 2 or 3.",
    quote: "there are three subtable formats defined",
    check: |font| {
        each(font, |context| {
            if (1..=3).contains(&context.format) {
                Vec::new()
            } else {
                vec![format!(
                    "{} has the format {}",
                    context.place, context.format
                )]
            }
        })
    },
};

/// The failure of a subtable of format 1, chained or not, whose rule sets
/// are not as many as the glyphs of its Coverage table.
fn sets_match_coverage(context: &Context, chained: bool) -> Vec<String> {
    if context.format != 1 || context.chained != chained {
        return Vec::new();
    }
    let covered = context.coverages.first().and_then(Coverage::len);
    match (context.sets, covered) {
        (Some(sets), Some(covered)) if sets != covered => vec![format!(
            "{} has {sets} rule sets, and its Coverage table has {covered} glyphs",
            context.place
        )],
        _ => Vec::new(),
    }
}

pub(crate) const SEQUENCE_RULE_SETS_MATCH_COVERAGE: Rule = Rule {
    id: "layout/sequence-rule-sets-match-coverage",
    source: section("Sequence context format 1: simple glyph contexts"),
    requirement: Requirement::Should,
    summary: "A sequence context subtable of format 1 should have a rule set for each glyph of its Coverage table.",
    quote: "The seqRuleSetCount should match the number of glyphs in the Coverage table.",
    check: |font| each(font, |context| sets_match_coverage(context, false)),
};

pub(crate) const CHAINED_SEQUENCE_RULE_SETS_MATCH_COVERAGE: Rule = Rule {
    id: "layout/chained-sequence-rule-sets-match-coverage",
    source: section("Chained sequence context format 1: simple glyph contexts"),
    requirement: Requirement::Should,
    summary: "A chained sequence context subtable of format 1 should have a rule set for each glyph of its Coverage table.",
    quote: "The chainedSeqRuleSetCount should match the number of glyphs in the Coverage table.",
    check: |font| each(font, |context| sets_match_coverage(context, true)),
};

pub(crate) const INPUT_GLYPH_COUNT: Rule = Rule {
    id: "layout/input-glyph-count",
    source: section("Sequence context format 1: simple glyph contexts"),
    requirement: Requirement::Defined,
    summary: "The input sequence of a contextual rule has at least one glyph.",
    quote: "The glyphCount value is the total number of glyphs in the input sequence, including the first glyph.",
    check: |font| {
        each(font, |context| {
            let empty = context.sequences.iter().filter(|s| s.glyphs == 0).count();
            if empty == 0 {
                Vec::new()
            } else {
                vec![format!(
                    "{} has {empty} rules with an input sequence of no glyph",
                    context.place
                )]
            }
        })
    },
};

pub(crate) const SEQUENCE_INDEX: Rule = Rule {
    id: "layout/sequence-index",
    source: section("Sequence lookup record"),
    requirement: Requirement::Defined,
    summary: "The sequenceIndex of a sequence lookup record is a position of the input sequence.",
    quote: "Index (zero-based) into the input glyph sequence.",
    check: |font| {
        each(font, |context| {
            let mut failures = Vec::new();
            for sequence in &context.sequences {
                for record in sequence.records.iter().filter(|r| r[0] >= sequence.glyphs) {
                    failures.push(format!(
                        "{}: a record acts at the position {} of an input sequence of {} glyphs",
                        context.place, record[0], sequence.glyphs
                    ));
                }
            }
            failures
        })
    },
};

pub(crate) const SEQUENCE_LOOKUP_INDEX: Rule = Rule {
    id: "layout/sequence-lookup-index",
    source: section("Sequence lookup record"),
    requirement: Requirement::Defined,
    summary: "The lookupListIndex of a sequence lookup record is the index of a lookup.",
    quote: "Index (zero-based) into the LookupList.",
    check: |font| {
        each(font, |context| {
            let mut failures = Vec::new();
            for record in context.sequences.iter().flat_map(|s| &s.records) {
                if usize::from(record[1]) >= context.lookups {
                    failures.push(format!(
                        "{}: a record applies the lookup {} of {}",
                        context.place, record[1], context.lookups
                    ));
                }
            }
            failures
        })
    },
};
