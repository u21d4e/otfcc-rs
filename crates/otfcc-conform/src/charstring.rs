//! How far to the left the outline of a Type 2 charstring reaches, by
//! Adobe Technical Note #5177.

/// The subroutines a charstring can call.
pub(crate) struct Subroutines<'a> {
    pub global: &'a [&'a [u8]],
    pub local: &'a [&'a [u8]],
}

/// How deep the technical note lets subroutine calls nest.
const NESTING: usize = 10;
/// More operands than any charstring format allows on the stack.
const STACK: usize = 513;
/// More operators than a charstring of the largest size can hold, so that
/// subroutines that call each other many times over come to an end.
const OPERATORS: usize = 1 << 20;

struct Machine<'a> {
    subroutines: &'a Subroutines<'a>,
    stack: Vec<f64>,
    x: f64,
    y: f64,
    hints: usize,
    width_read: bool,
    x_min: Option<f64>,
    operators: usize,
}

/// The least x of the outline `charstring` draws, or `None` when it draws
/// nothing; an error says why the charstring could not be followed.
pub(crate) fn x_min(
    charstring: &[u8],
    subroutines: &Subroutines<'_>,
) -> Result<Option<f64>, String> {
    let mut machine = Machine {
        subroutines,
        stack: Vec::new(),
        x: 0.0,
        y: 0.0,
        hints: 0,
        width_read: false,
        x_min: None,
        operators: 0,
    };
    if machine.run(charstring, 0)? {
        Ok(machine.x_min)
    } else {
        Err("it ends without endchar".to_owned())
    }
}

/// The number the technical note adds to the operand of a call to one of
/// `count` subroutines.
fn bias(count: usize) -> i64 {
    match count {
        0..1240 => 107,
        1240..33900 => 1131,
        _ => 32768,
    }
}

impl Machine<'_> {
    /// Runs `code`; whether it reached endchar.
    fn run(&mut self, code: &[u8], depth: usize) -> Result<bool, String> {
        let mut at = 0;
        let truncated = || "it ends inside an operand".to_owned();
        while let Some(&byte) = code.get(at) {
            at += 1;
            let operand = match byte {
                28 => {
                    let bytes = code.get(at..at + 2).ok_or_else(truncated)?;
                    at += 2;
                    f64::from(i16::from_be_bytes([bytes[0], bytes[1]]))
                }
                32..=246 => f64::from(byte) - 139.0,
                247..=254 => {
                    let low = f64::from(*code.get(at).ok_or_else(truncated)?);
                    at += 1;
                    if byte < 251 {
                        f64::from(byte - 247) * 256.0 + low + 108.0
                    } else {
                        -f64::from(byte - 251) * 256.0 - low - 108.0
                    }
                }
                255 => {
                    let bytes = code.get(at..at + 4).ok_or_else(truncated)?;
                    at += 4;
                    f64::from(i32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
                        / 65536.0
                }
                _ => {
                    self.operators += 1;
                    if self.operators > OPERATORS {
                        return Err("it runs too many operators".to_owned());
                    }
                    match byte {
                        10 | 29 => {
                            let subroutines = if byte == 10 {
                                self.subroutines.local
                            } else {
                                self.subroutines.global
                            };
                            // The operand is a small whole number.
                            #[allow(clippy::cast_possible_truncation)]
                            let number = self.stack.pop().ok_or("a call has no operand")? as i64
                                + bias(subroutines.len());
                            let subroutine = usize::try_from(number)
                                .ok()
                                .and_then(|number| subroutines.get(number))
                                .ok_or_else(|| format!("it calls subroutine {number}"))?;
                            if depth == NESTING {
                                return Err("its subroutine calls nest too deep".to_owned());
                            }
                            if self.run(subroutine, depth + 1)? {
                                return Ok(true);
                            }
                        }
                        11 => return Ok(false),
                        14 => {
                            let width = matches!(self.stack.len(), 1 | 5);
                            self.read_width(width);
                            return if self.stack.is_empty() {
                                Ok(true)
                            } else {
                                Err("endchar has operands".to_owned())
                            };
                        }
                        19 | 20 => {
                            self.stems();
                            at += self.hints.div_ceil(8);
                            if at > code.len() {
                                return Err("it ends inside a hint mask".to_owned());
                            }
                        }
                        12 => {
                            let second = *code.get(at).ok_or_else(truncated)?;
                            at += 1;
                            self.flex(second)?;
                        }
                        _ => self.operator(byte)?,
                    }
                    continue;
                }
            };
            if self.stack.len() == STACK {
                return Err("it has too many operands".to_owned());
            }
            self.stack.push(operand);
        }
        Ok(false)
    }

    /// Takes the width off the stack if this is the first operator that
    /// clears the stack and `present` says it has one more operand than it
    /// uses.
    fn read_width(&mut self, present: bool) {
        if !self.width_read && present && !self.stack.is_empty() {
            self.stack.remove(0);
        }
        self.width_read = true;
    }

    fn stems(&mut self) {
        self.read_width(self.stack.len() % 2 == 1);
        self.hints += self.stack.len() / 2;
        self.stack.clear();
    }

    /// The operands of an operator, which must come in groups of `group`
    /// after the first `extra`.
    fn operands(&mut self, group: usize, extra: usize) -> Result<Vec<f64>, String> {
        let operands = std::mem::take(&mut self.stack);
        if operands.len() > extra && (operands.len() - extra).is_multiple_of(group) {
            Ok(operands)
        } else {
            Err(format!("an operator has {} operands", operands.len()))
        }
    }

    fn reach(&mut self, x: f64) {
        self.x_min = Some(self.x_min.map_or(x, |least| least.min(x)));
    }

    fn line(&mut self, dx: f64, dy: f64) {
        self.reach(self.x);
        self.x += dx;
        self.y += dy;
        self.reach(self.x);
    }

    /// A Bézier curve from the current point; each pair is relative to the
    /// point before it.
    fn curve(&mut self, d: [f64; 6]) {
        let p0 = self.x;
        let p1 = p0 + d[0];
        let p2 = p1 + d[2];
        let p3 = p2 + d[4];
        self.reach(p0);
        self.reach(p3);
        // The x of the curve is extreme where its derivative,
        // a·t² + b·t + c up to a factor, is zero.
        let a = p3 - 3.0 * p2 + 3.0 * p1 - p0;
        let b = 2.0 * (p2 - 2.0 * p1 + p0);
        let c = p1 - p0;
        let roots = if a == 0.0 {
            [if b == 0.0 { f64::NAN } else { -c / b }, f64::NAN]
        } else {
            let root = (b * b - 4.0 * a * c).sqrt();
            [(-b + root) / (2.0 * a), (-b - root) / (2.0 * a)]
        };
        for t in roots {
            if t > 0.0 && t < 1.0 {
                let s = 1.0 - t;
                self.reach(
                    s * s * s * p0 + 3.0 * s * s * t * p1 + 3.0 * s * t * t * p2 + t * t * t * p3,
                );
            }
        }
        self.x = p3;
        self.y += d[1] + d[3] + d[5];
    }

    /// Curves that start and end along the axes, by turns; `horizontal` is
    /// how the first one starts.
    fn turning_curves(&mut self, mut horizontal: bool) -> Result<(), String> {
        let operands = std::mem::take(&mut self.stack);
        let mut rest = operands.as_slice();
        while rest.len() >= 4 {
            let (curve, last) = if rest.len() == 5 {
                (rest, rest[4])
            } else {
                (&rest[..4], 0.0)
            };
            if horizontal {
                self.curve([curve[0], 0.0, curve[1], curve[2], last, curve[3]]);
            } else {
                self.curve([0.0, curve[0], curve[1], curve[2], curve[3], last]);
            }
            rest = &rest[curve.len()..];
            horizontal = !horizontal;
        }
        if rest.is_empty() && !operands.is_empty() {
            Ok(())
        } else {
            Err(format!("an operator has {} operands", operands.len()))
        }
    }

    fn operator(&mut self, operator: u8) -> Result<(), String> {
        match operator {
            1 | 3 | 18 | 23 => self.stems(),
            4 | 21 | 22 => {
                let used = if operator == 21 { 2 } else { 1 };
                self.read_width(self.stack.len() > used);
                let operands = self.operands(used, 0)?;
                if operands.len() != used {
                    return Err(format!("a moveto has {} operands", operands.len()));
                }
                match operator {
                    4 => self.y += operands[0],
                    22 => self.x += operands[0],
                    _ => {
                        self.x += operands[0];
                        self.y += operands[1];
                    }
                }
            }
            5 => {
                for pair in self.operands(2, 0)?.chunks_exact(2) {
                    self.line(pair[0], pair[1]);
                }
            }
            6 | 7 => {
                let mut horizontal = operator == 6;
                for length in self.operands(1, 0)? {
                    if horizontal {
                        self.line(length, 0.0);
                    } else {
                        self.line(0.0, length);
                    }
                    horizontal = !horizontal;
                }
            }
            8 => {
                for d in self.operands(6, 0)?.chunks_exact(6) {
                    self.curve([d[0], d[1], d[2], d[3], d[4], d[5]]);
                }
            }
            24 => {
                let operands = self.operands(6, 2)?;
                let (curves, line) = operands.split_at(operands.len() - 2);
                for d in curves.chunks_exact(6) {
                    self.curve([d[0], d[1], d[2], d[3], d[4], d[5]]);
                }
                self.line(line[0], line[1]);
            }
            25 => {
                let operands = self.operands(2, 6)?;
                let (lines, d) = operands.split_at(operands.len() - 6);
                for pair in lines.chunks_exact(2) {
                    self.line(pair[0], pair[1]);
                }
                self.curve([d[0], d[1], d[2], d[3], d[4], d[5]]);
            }
            26 | 27 => {
                let extra = self.stack.len() % 2;
                let operands = self.operands(4, extra)?;
                let mut across = if extra == 1 { operands[0] } else { 0.0 };
                for d in operands[extra..].chunks_exact(4) {
                    if operator == 26 {
                        self.curve([across, d[0], d[1], d[2], 0.0, d[3]]);
                    } else {
                        self.curve([d[0], across, d[1], d[2], d[3], 0.0]);
                    }
                    across = 0.0;
                }
            }
            30 => self.turning_curves(false)?,
            31 => self.turning_curves(true)?,
            _ => return Err(format!("it has the operator {operator}")),
        }
        Ok(())
    }

    /// The operators that draw two curves, 12 34 to 12 37.
    fn flex(&mut self, second: u8) -> Result<(), String> {
        let count = match second {
            34 => 7,
            35 => 13,
            36 => 9,
            37 => 11,
            _ => return Err(format!("it has the operator 12 {second}")),
        };
        let d = std::mem::take(&mut self.stack);
        if d.len() != count {
            return Err(format!("a flex operator has {} operands", d.len()));
        }
        let (first, second) = match second {
            34 => (
                [d[0], 0.0, d[1], d[2], d[3], 0.0],
                [d[4], 0.0, d[5], -d[2], d[6], 0.0],
            ),
            35 => (
                [d[0], d[1], d[2], d[3], d[4], d[5]],
                [d[6], d[7], d[8], d[9], d[10], d[11]],
            ),
            36 => (
                [d[0], d[1], d[2], d[3], d[4], 0.0],
                [d[5], 0.0, d[6], d[7], d[8], -(d[1] + d[3] + d[7])],
            ),
            _ => {
                let dx = d[0] + d[2] + d[4] + d[6] + d[8];
                let dy = d[1] + d[3] + d[5] + d[7] + d[9];
                let last = if dx.abs() > dy.abs() {
                    [d[10], -dy]
                } else {
                    [-dx, d[10]]
                };
                (
                    [d[0], d[1], d[2], d[3], d[4], d[5]],
                    [d[6], d[7], d[8], d[9], last[0], last[1]],
                )
            }
        };
        self.curve(first);
        self.curve(second);
        Ok(())
    }
}
