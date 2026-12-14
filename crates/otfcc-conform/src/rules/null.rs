//! The rule that an offset is NULL only where the specification says it
//! may be, for the offsets of the `GSUB`, `GPOS`, `GDEF` and `BASE` tables.
use crate::rules::layout::Table;
use crate::sfnt::Sfnt;
use crate::{Document, Outcome, Requirement, Rule, Source};

/// A walk down the offsets of one table. The fields it follows with
/// [`Walk::child`] are those the specification does not say may be NULL.
struct Walk<'a> {
    table: Table<'a>,
    /// The NULL offsets found, each named by its field and its place.
    found: Vec<String>,
}

type Read<T> = Result<T, Outcome>;

/// What walks one table.
type Follow = fn(&mut Walk<'_>) -> Read<()>;

impl Walk<'_> {
    fn u16(&self, at: usize) -> Read<usize> {
        self.table.offset(at)
    }

    fn u32(&self, at: usize) -> Read<usize> {
        Ok(usize::try_from(self.table.u32(at)?).unwrap_or(usize::MAX))
    }

    /// Where the table starts that `offset`, counted from `base`, points
    /// to; a NULL offset is noted as `field` of `place`.
    fn target(&mut self, base: usize, offset: usize, field: &str, place: &str) -> Option<usize> {
        if offset == 0 {
            self.found
                .push(format!("{field} of {place} in '{}'", self.table.name()));
            None
        } else {
            Some(base.saturating_add(offset))
        }
    }

    /// The table the Offset16 at `at` points to from `base`.
    fn child(&mut self, base: usize, at: usize, field: &str, place: &str) -> Read<Option<usize>> {
        let offset = self.u16(at)?;
        Ok(self.target(base, offset, field, place))
    }

    /// The table the Offset16 at `at` points to from `base`, where the
    /// offset may be NULL.
    fn optional(&self, base: usize, at: usize) -> Read<Option<usize>> {
        Ok(Some(self.u16(at)?)
            .filter(|&offset| offset != 0)
            .map(|offset| base + offset))
    }

    /// The tables an array of Offset16 points to from `base`; the count of
    /// the array is at `at`, right before it.
    fn children(&mut self, base: usize, at: usize, field: &str, place: &str) -> Read<Vec<usize>> {
        let mut tables = Vec::new();
        for index in 0..self.u16(at)? {
            let field = format!("{field}[{index}]");
            tables.extend(self.child(base, at + 2 + 2 * index, &field, place)?);
        }
        Ok(tables)
    }

    /// The tables the records of a list point to from `base`; the list is
    /// at `at`: a count, then records of a tag and an Offset16.
    fn tagged(&mut self, base: usize, at: usize, field: &str, place: &str) -> Read<Vec<usize>> {
        let mut tables = Vec::new();
        for index in 0..self.u16(at)? {
            let record = at + 2 + 6 * index;
            let place = format!("record {index} of {place}");
            tables.extend(self.child(base, record + 4, field, &place)?);
        }
        Ok(tables)
    }

    /// A `GSUB` or `GPOS` table, whose extension subtables are of the
    /// lookup type `extension`.
    fn layout(&mut self, extension: usize) -> Read<()> {
        if let Some(scripts) = self.child(0, 4, "scriptListOffset", "the header")? {
            for script in self.tagged(scripts, scripts, "scriptOffset", "the ScriptList")? {
                self.tagged(script, script + 2, "langSysOffset", "a Script table")?;
            }
        }
        if let Some(features) = self.child(0, 6, "featureListOffset", "the header")? {
            self.tagged(features, features, "featureOffset", "the FeatureList")?;
        }
        if let Some(lookups) = self.child(0, 8, "lookupListOffset", "the header")? {
            let lookups = self.children(lookups, lookups, "lookupOffsets", "the LookupList")?;
            for (index, lookup) in lookups.into_iter().enumerate() {
                let kind = self.u16(lookup)?;
                let place = format!("lookup {index}");
                for subtable in self.children(lookup, lookup + 4, "subtableOffsets", &place)? {
                    self.lookup_subtable(extension, kind, subtable, &place)?;
                }
            }
        }
        if self.u16(2)? >= 1
            && let variations @ 1.. = self.u32(10)?
        {
            self.feature_variations(variations)?;
        }
        Ok(())
    }

    fn lookup_subtable(
        &mut self,
        extension: usize,
        kind: usize,
        at: usize,
        lookup: &str,
    ) -> Read<()> {
        let place = format!("a subtable of {lookup}");
        if kind != extension {
            return self.subtable(extension == 7, kind, at, &place);
        }
        if self.u16(at)? != 1 {
            return Ok(());
        }
        let kind = self.u16(at + 2)?;
        let offset = self.u32(at + 4)?;
        match self.target(at, offset, "extensionOffset", &place) {
            Some(target) if kind != extension => {
                self.subtable(extension == 7, kind, target, &place)
            }
            _ => Ok(()),
        }
    }

    /// A lookup subtable that is not an extension subtable.
    fn subtable(&mut self, substitution: bool, kind: usize, at: usize, place: &str) -> Read<()> {
        let format = self.u16(at)?;
        match (substitution, kind, format) {
            (true, 5, _) | (false, 7, _) => return self.context(at, format, place),
            (true, 6, _) | (false, 8, _) => return self.chained(at, format, place),
            (true, 1, 1 | 2) | (false, 1, 1 | 2) | (false, 3, 1) => {}
            (true, 2 | 3, 1) => {
                let field = if kind == 2 {
                    "sequenceOffsets"
                } else {
                    "alternateSetOffsets"
                };
                self.children(at, at + 4, field, place)?;
            }
            (true, 4, 1) => {
                for set in self.children(at, at + 4, "ligatureSetOffsets", place)? {
                    self.children(
                        set,
                        set,
                        "ligatureOffsets",
                        &format!("a LigatureSet of {place}"),
                    )?;
                }
            }
            (true, 8, 1) => {
                let lookahead = at + 6 + 2 * self.u16(at + 4)?;
                self.children(at, at + 4, "backtrackCoverageOffsets", place)?;
                self.children(at, lookahead, "lookaheadCoverageOffsets", place)?;
            }
            (false, 2, 1) => {
                self.children(at, at + 8, "pairSetOffsets", place)?;
            }
            (false, 2, 2) => {
                self.child(at, at + 8, "classDef1Offset", place)?;
                self.child(at, at + 10, "classDef2Offset", place)?;
            }
            (false, 4..=6, 1) => {
                let names = match kind {
                    4 => ["baseCoverageOffset", "markArrayOffset", "baseArrayOffset"],
                    5 => [
                        "ligatureCoverageOffset",
                        "markArrayOffset",
                        "ligatureArrayOffset",
                    ],
                    _ => [
                        "mark2CoverageOffset",
                        "mark1ArrayOffset",
                        "mark2ArrayOffset",
                    ],
                };
                self.child(at, at + 4, names[0], place)?;
                if let Some(marks) = self.child(at, at + 8, names[1], place)? {
                    for index in 0..self.u16(marks)? {
                        let field = format!("markAnchorOffset of mark record {index}");
                        self.child(marks, marks + 4 + 4 * index, &field, place)?;
                    }
                }
                let array = self.child(at, at + 10, names[2], place)?;
                if let (5, Some(array)) = (kind, array) {
                    self.children(array, array, "ligatureAttachOffsets", place)?;
                }
            }
            _ => return Ok(()),
        }
        // Every format that gets here has its first Coverage offset in the
        // same place.
        let field = if !substitution && (4..=6).contains(&kind) {
            if kind == 6 {
                "mark1CoverageOffset"
            } else {
                "markCoverageOffset"
            }
        } else {
            "coverageOffset"
        };
        self.child(at, at + 2, field, place)?;
        Ok(())
    }

    /// The rule sets of a contextual subtable of format 1 or 2, whose
    /// offsets may be NULL; the count of the sets is at `at`.
    fn rule_sets(&mut self, subtable: usize, at: usize, field: &str, place: &str) -> Read<()> {
        for index in 0..self.u16(at)? {
            if let Some(set) = self.optional(subtable, at + 2 + 2 * index)? {
                self.children(set, set, field, &format!("a rule set of {place}"))?;
            }
        }
        Ok(())
    }

    fn context(&mut self, at: usize, format: usize, place: &str) -> Read<()> {
        match format {
            1 => {
                self.child(at, at + 2, "coverageOffset", place)?;
                self.rule_sets(at, at + 4, "seqRuleOffsets", place)
            }
            2 => {
                self.child(at, at + 2, "coverageOffset", place)?;
                self.child(at, at + 4, "classDefOffset", place)?;
                self.rule_sets(at, at + 6, "classSeqRuleOffsets", place)
            }
            3 => {
                // seqLookupCount stands between glyphCount and the array.
                for index in 0..self.u16(at + 2)? {
                    let field = format!("coverageOffsets[{index}]");
                    self.child(at, at + 6 + 2 * index, &field, place)?;
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    fn chained(&mut self, at: usize, format: usize, place: &str) -> Read<()> {
        match format {
            1 => {
                self.child(at, at + 2, "coverageOffset", place)?;
                self.rule_sets(at, at + 4, "chainedSeqRuleOffsets", place)
            }
            2 => {
                self.child(at, at + 2, "coverageOffset", place)?;
                self.child(at, at + 4, "backtrackClassDefOffset", place)?;
                self.child(at, at + 6, "inputClassDefOffset", place)?;
                self.child(at, at + 8, "lookaheadClassDefOffset", place)?;
                self.rule_sets(at, at + 10, "chainedClassSeqRuleOffsets", place)
            }
            3 => {
                let mut count_at = at + 2;
                for field in [
                    "backtrackCoverageOffsets",
                    "inputCoverageOffsets",
                    "lookaheadCoverageOffsets",
                ] {
                    self.children(at, count_at, field, place)?;
                    count_at += 2 + 2 * self.u16(count_at)?;
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    fn feature_variations(&mut self, at: usize) -> Read<()> {
        for index in 0..self.u32(at + 4)? {
            let record = at + 8 + 8 * index;
            let place = format!("FeatureVariation record {index}");
            if let conditions @ 1.. = self.u32(record)? {
                let set = at.saturating_add(conditions);
                for condition in 0..self.u16(set)? {
                    let field = format!("conditionOffsets[{condition}]");
                    let offset = self.u32(set + 2 + 4 * condition)?;
                    self.target(set, offset, &field, &place);
                }
            }
            if let substitutions @ 1.. = self.u32(record + 4)? {
                let table = at.saturating_add(substitutions);
                for substitution in 0..self.u16(table + 4)? {
                    let field = format!("alternateFeatureOffset of substitution {substitution}");
                    let offset = self.u32(table + 6 + 6 * substitution + 2)?;
                    self.target(table, offset, &field, &place);
                }
            }
        }
        Ok(())
    }

    fn gdef(&mut self) -> Read<()> {
        if let Some(list) = self.optional(0, 6)? {
            let place = "the AttachList";
            self.child(list, list, "coverageOffset", place)?;
            self.children(list, list + 2, "attachPointOffsets", place)?;
        }
        if let Some(list) = self.optional(0, 8)? {
            let place = "the LigCaretList";
            self.child(list, list, "coverageOffset", place)?;
            for glyph in self.children(list, list + 2, "ligGlyphOffsets", place)? {
                for caret in self.children(glyph, glyph, "caretValueOffsets", "a LigGlyph table")? {
                    if self.u16(caret)? == 3 {
                        self.child(caret, caret + 4, "deviceOffset", "a CaretValue table")?;
                    }
                }
            }
        }
        if self.u16(2)? >= 2
            && let Some(sets) = self.optional(0, 12)?
        {
            for index in 0..self.u16(sets + 2)? {
                let field = format!("coverageOffsets[{index}]");
                let offset = self.u32(sets + 4 + 4 * index)?;
                self.target(sets, offset, &field, "the MarkGlyphSets table");
            }
        }
        Ok(())
    }

    fn base(&mut self) -> Read<()> {
        for (header, axis) in [
            (4, "the horizontal Axis table"),
            (6, "the vertical Axis table"),
        ] {
            let Some(at) = self.optional(0, header)? else {
                continue;
            };
            let Some(scripts) = self.child(at, at + 2, "baseScriptListOffset", axis)? else {
                continue;
            };
            let list = format!("the BaseScriptList of {axis}");
            for script in self.tagged(scripts, scripts, "baseScriptOffset", &list)? {
                let place = format!("a BaseScript table of {axis}");
                if let Some(values) = self.optional(script, script)? {
                    let place = format!("the BaseValues table of {place}");
                    self.children(values, values + 2, "baseCoordOffsets", &place)?;
                }
                self.tagged(script, script + 4, "minMaxOffset", &place)?;
            }
        }
        Ok(())
    }
}

pub(crate) const OFFSET_NOT_NULL: Rule = Rule {
    id: "otff/offset-not-null",
    source: Source {
        document: Document::OpenType,
        chapter: "otff",
        section: "Data Types",
    },
    requirement: Requirement::Must,
    summary: "In the GSUB, GPOS, GDEF and BASE tables, an offset to a subtable must not be NULL unless the description of its field says that it may be.",
    quote: "For cases in which subtable offset fields are not documented as permitting NULL values, font compilers must include a subtable of the indicated format",
    check: |font: &Sfnt<'_>| {
        let walks: [(&'static [u8; 4], Follow); 4] = [
            (b"GSUB", |walk| walk.layout(7)),
            (b"GPOS", |walk| walk.layout(9)),
            (b"GDEF", |walk| walk.gdef()),
            (b"BASE", |walk| walk.base()),
        ];
        let mut found = Vec::new();
        let mut unread = None;
        let mut tables = 0;
        for (tag, walk_table) in walks {
            let Some(table) = Table::find(font, tag)? else {
                continue;
            };
            tables += 1;
            let mut walk = Walk {
                table,
                found: Vec::new(),
            };
            if let Err(outcome) = walk_table(&mut walk) {
                unread.get_or_insert(outcome);
            }
            found.extend(walk.found);
        }
        if tables == 0 {
            return Err(Outcome::NotApplicable(
                "the font has none of the tables GSUB, GPOS, GDEF and BASE".to_owned(),
            ));
        }
        match unread {
            Some(outcome) if found.is_empty() => Err(outcome),
            _ => Ok(found),
        }
    },
};
