//! Numeric row formulas. Parse before looking up any cells, including syntax
//! in skipped branches. Execution only moves forward and resolves columns on demand.

use anyhow::{Context, Result, bail, ensure};
use rust_decimal::{Decimal, RoundingStrategy};

type Cell = Option<Decimal>;

const MAX_BYTES: usize = 4096;
const MAX_DEPTH: usize = 32;

#[derive(Clone, Copy)]
enum Op<'a> {
    Number(Decimal),
    Column {
        key: &'a str,
        start: usize,
        end: usize,
    },
    Negate,
    Binary(&'a str),
    Round,
    Sum,
    // IF skips both arms when the condition is blank.
    Branch {
        otherwise: usize,
        end: usize,
    },
    Jump(usize),
    // COALESCE leaves the first nonempty value on the stack.
    KeepPresent(usize),
}

struct Parser<'a> {
    size: usize,
    rest: &'a str,
    code: Vec<Op<'a>>,
}

impl<'a> Parser<'a> {
    fn take(&mut self, prefix: &str) -> bool {
        self.rest = self.rest.trim_start();
        if let Some(rest) = self.rest.strip_prefix(prefix) {
            self.rest = rest;
            true
        } else {
            false
        }
    }

    fn require(&mut self, token: &str) -> Result<()> {
        ensure!(self.take(token), "公式缺少 {token}");
        Ok(())
    }

    fn span(&mut self, keep: impl Fn(char) -> bool) -> &'a str {
        let before = self.rest;
        self.rest = self.rest.trim_start_matches(keep);
        &before[..before.len() - self.rest.len()]
    }

    fn expression(&mut self, min: u8, depth: usize) -> Result<()> {
        ensure!(depth <= MAX_DEPTH, "公式嵌套超过 {MAX_DEPTH} 层");
        self.atom(depth)?;
        let mut compared = false;
        loop {
            self.rest = self.rest.trim_start();
            let (op, precedence) = match self.rest.as_bytes().first() {
                Some(b'+' | b'-') => (&self.rest[..1], 2),
                Some(b'*' | b'/') => (&self.rest[..1], 3),
                Some(b'=' | b'<' | b'>' | b'!') => {
                    let width = if ["==", "<=", ">=", "<>", "!="]
                        .iter()
                        .any(|&op| self.rest.starts_with(op))
                    {
                        2
                    } else {
                        ensure!(!self.rest.starts_with('!'), "无效比较运算符");
                        1
                    };
                    (&self.rest[..width], 1)
                }
                _ => break,
            };
            if precedence < min {
                break;
            }
            if precedence == 1 {
                ensure!(!compared, "连续比较需用括号分隔");
                compared = true;
            }
            self.rest = &self.rest[op.len()..];
            self.expression(precedence + 1, depth + 1)?;
            self.code.push(Op::Binary(op));
        }
        Ok(())
    }

    fn atom(&mut self, depth: usize) -> Result<()> {
        self.rest = self.rest.trim_start();
        let start = self.size - self.rest.len();
        let first = self.rest.chars().next().context("公式缺少操作数")?;
        match first {
            '+' | '-' => {
                self.rest = &self.rest[1..];
                self.expression(4, depth + 1)?;
                if first == '-' {
                    self.code.push(Op::Negate);
                }
            }
            '(' => {
                self.rest = &self.rest[1..];
                self.expression(1, depth + 1)?;
                self.require(")")?;
            }
            '[' => {
                let (key, rest) = self.rest[1..].split_once(']').context("未闭合的列引用")?;
                ensure!(!key.trim().is_empty(), "空列引用");
                self.rest = rest;
                self.code.push(Op::Column {
                    key: key.trim(),
                    start,
                    end: self.size - rest.len(),
                });
            }
            '0'..='9' | '.' => {
                let literal = self.span(|ch| ch.is_ascii_digit() || ch == '.');
                let number = Decimal::from_str_exact(literal)
                    .map_err(|_| anyhow::anyhow!("无效或超出精度的数值"))?;
                self.code.push(Op::Number(number));
            }
            ch if ch.is_alphabetic() || ch == '_' => {
                let key = self.span(|ch| ch.is_alphanumeric() || ch == '_');
                if self.take("(") {
                    self.call(key, depth + 1)?;
                } else {
                    self.code.push(Op::Column {
                        key,
                        start,
                        end: start + key.len(),
                    });
                }
            }
            _ => bail!("公式含无效符号"),
        }
        Ok(())
    }

    fn call(&mut self, key: &str, depth: usize) -> Result<()> {
        match key.to_ascii_uppercase().as_str() {
            "IF" => {
                self.expression(1, depth)?;
                self.require(",")?;
                let branch = self.code.len();
                self.code.push(Op::Jump(0));
                self.expression(1, depth)?;
                self.require(",")?;
                let skip = self.code.len();
                self.code.push(Op::Jump(0));
                self.expression(1, depth)?;
                let end = self.code.len();
                self.code[branch] = Op::Branch {
                    otherwise: skip + 1,
                    end,
                };
                self.code[skip] = Op::Jump(end);
            }
            "ROUND" => {
                self.expression(1, depth)?;
                if self.take(",") {
                    self.expression(1, depth)?;
                } else {
                    self.code.push(Op::Number(Decimal::ZERO));
                }
                self.code.push(Op::Round);
            }
            "COALESCE" => {
                self.expression(1, depth)?;
                let mut skips = Vec::new();
                while self.take(",") {
                    skips.push(self.code.len());
                    self.code.push(Op::Jump(0));
                    self.expression(1, depth)?;
                }
                let end = self.code.len();
                for pc in skips {
                    self.code[pc] = Op::KeepPresent(end);
                }
            }
            "SUM" => {
                self.expression(1, depth)?;
                while self.take(",") {
                    self.expression(1, depth)?;
                    self.code.push(Op::Sum);
                }
            }
            _ => bail!("不支持的公式函数"),
        }
        self.require(")")
    }
}

fn combine(op: Op<'_>, lhs: Cell, rhs: Cell) -> Result<Cell> {
    let (Some(left), Some(right)) = (lhs, rhs) else {
        return Ok(if matches!(op, Op::Sum) {
            lhs.or(rhs)
        } else {
            None
        });
    };
    let flag = |yes| Some(if yes { Decimal::ONE } else { Decimal::ZERO });
    let result = match op {
        Op::Sum | Op::Binary("+") => left.checked_add(right),
        Op::Binary("-") => left.checked_sub(right),
        Op::Binary("*") => left.checked_mul(right),
        Op::Binary("/") => {
            ensure!(!right.is_zero(), "除数不能为零");
            left.checked_div(right)
        }
        Op::Binary("=" | "==") => flag(left == right),
        Op::Binary("!=" | "<>") => flag(left != right),
        Op::Binary("<") => flag(left < right),
        Op::Binary(">") => flag(left > right),
        Op::Binary("<=") => flag(left <= right),
        Op::Binary(">=") => flag(left >= right),
        Op::Round => {
            let places = right.trunc().mantissa();
            ensure!(
                right.fract().is_zero() && (0..=i128::from(Decimal::MAX_SCALE)).contains(&places),
                "ROUND 位数必须是 0 至 28 的整数"
            );
            Some(left.round_dp_with_strategy(places as u32, RoundingStrategy::MidpointAwayFromZero))
        }
        _ => bail!("无效的二元运算"),
    };
    ensure!(result.is_some(), "公式数值溢出");
    Ok(result)
}

pub(crate) struct Program<'a>(Vec<Op<'a>>);

pub(crate) fn compile(expression: &str) -> Result<Program<'_>> {
    ensure!(
        expression.len() <= MAX_BYTES,
        "公式长度超过 {MAX_BYTES} 字节"
    );
    let mut parser = Parser {
        size: expression.len(),
        rest: expression,
        code: Vec::new(),
    };
    parser.take("=");
    parser.expression(1, 0)?;
    ensure!(parser.rest.trim().is_empty(), "公式末尾有多余内容");

    Ok(Program(parser.code))
}

/// 只重写解析出的引用，函数名、空格与相似前缀均保持不变。
pub(crate) fn bind(expression: &str, resolve: impl Fn(&str) -> Result<String>) -> Result<String> {
    let mut output = String::with_capacity(expression.len());
    let mut at = 0;
    for token in compile(expression)?.0 {
        if let Op::Column { key, start, end } = token {
            output.push_str(&expression[at..start]);
            output.push('[');
            output.push_str(&resolve(key)?);
            output.push(']');
            at = end;
        }
    }
    output.push_str(&expression[at..]);
    ensure!(
        output.len() <= MAX_BYTES,
        "绑定列标识后的公式长度超过 {MAX_BYTES} 字节"
    );
    Ok(output)
}

pub(crate) fn run(
    program: &Program<'_>,
    resolve: &mut dyn FnMut(&str) -> Result<Cell>,
) -> Result<Cell> {
    let mut stack: Vec<Cell> = Vec::new();
    let mut pc = 0;
    while let Some(&op) = program.0.get(pc) {
        pc += 1;
        match op {
            Op::Number(number) => stack.push(Some(number)),
            Op::Column { key, .. } => stack.push(resolve(key)?),
            Op::Negate => {
                let value = stack.pop().context("缺少单目操作数")?;
                stack.push(value.map(|x| -x));
            }
            Op::Branch { otherwise, end } => match stack.pop().context("缺少条件")? {
                None => {
                    stack.push(None);
                    pc = end;
                }
                Some(test) if test.is_zero() => pc = otherwise,
                Some(_) => {}
            },
            Op::Jump(target) => pc = target,
            Op::KeepPresent(end) => {
                if stack.last().context("缺少候选值")?.is_some() {
                    pc = end;
                } else {
                    stack.pop();
                }
            }
            Op::Binary(_) | Op::Round | Op::Sum => {
                let rhs = stack.pop().context("缺少右操作数")?;
                let lhs = stack.pop().context("缺少左操作数")?;
                stack.push(combine(op, lhs, rhs)?);
            }
        }
    }
    ensure!(stack.len() == 1, "公式结果无效");
    Ok(stack[0])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn evaluate(expression: &str, resolve: &mut dyn FnMut(&str) -> Result<Cell>) -> Result<Cell> {
        run(&compile(expression)?, resolve)
    }

    fn calc(expression: &str) -> Result<Cell> {
        evaluate(expression, &mut |col| match col {
            "空" => Ok(None),
            "零" => Ok(Some(Decimal::ZERO)),
            "unit_price" => Ok(Some(Decimal::new(225, 2))),
            "总 数-1" => Ok(Some(Decimal::new(4, 0))),
            _ => bail!("未知列"),
        })
    }

    #[test]
    fn arithmetic_uses_decimal_and_left_associativity() -> Result<()> {
        assert_eq!(calc("=0.1 + 0.2")?, Some(Decimal::new(3, 1)));
        assert_eq!(
            calc("=[总 数-1] * unit_price - 5 - 2")?,
            Some(Decimal::new(2, 0))
        );
        assert_eq!(
            calc("18 / 3 / 2 + -(-1) * (+2 + 1)")?,
            Some(Decimal::new(6, 0))
        );
        assert_eq!(calc("round(-2.345, 2)")?, Some(Decimal::new(-235, 2)));
        assert_eq!(calc("ROUND(2.5)")?, Some(Decimal::new(3, 0)));
        Ok(())
    }

    #[test]
    fn blanks_propagate_except_for_explicit_defaults_and_sums() -> Result<()> {
        assert_eq!(calc("空 + 1")?, None);
        assert_eq!(calc("IF(空 = 零, 1, 2)")?, None);
        assert_eq!(calc("SUM(空, 空)")?, None);
        assert_eq!(calc("SUM(空, 1, 空, -1)")?, Some(Decimal::ZERO));
        assert_eq!(calc("COALESCE(空, 零, 1/0)")?, Some(Decimal::ZERO));
        Ok(())
    }

    #[test]
    fn branches_are_lazy_but_syntax_is_always_checked() -> Result<()> {
        assert_eq!(
            calc("2 + if(零, 1/0, IF(2>=1, 5, 错列))*2")?,
            Some(Decimal::new(12, 0))
        );
        assert_eq!(
            calc("if(1<>2, coalesce(空, 3, 错列), 1/0)")?,
            Some(Decimal::new(3, 0))
        );
        assert_eq!(calc("IF(空, 1/0, 错列)")?, None);
        assert!(calc("IF(1, 2, 3+)").is_err());
        assert!(calc("COALESCE(零, UNKNOWN(3))").is_err());
        Ok(())
    }

    #[test]
    fn only_selected_columns_are_resolved() -> Result<()> {
        let mut visited = Vec::new();
        let result = evaluate(
            "=IF(预付 <= 0, COALESCE([折 扣], 8, 差额), 余额)",
            &mut |key| {
                visited.push(key.to_owned());
                Ok((key == "预付").then_some(Decimal::ZERO))
            },
        )?;
        assert_eq!(result, Some(Decimal::new(8, 0)));
        assert_eq!(visited, ["预付", "折 扣"]);
        Ok(())
    }

    #[test]
    fn rejects_invalid_values_and_unbounded_inputs() {
        for bad in [
            "1/0",
            "ROUND(1, -1)",
            "ROUND(1, 29)",
            "ROUND(1, 1.5)",
            "4.5.6",
            "79228162514264337593543950335+1",
            "[]",
            "[空",
            "SUM()",
            "IF(1,2)",
            "1+2)",
            "2<1<4",
            "1;2",
            "1 !== 零",
            "∞",
            "错列",
            "",
        ] {
            assert!(calc(bad).is_err(), "{bad}");
        }
        assert!(calc(&format!("{}1", "-".repeat(MAX_DEPTH + 1))).is_err());
        assert!(calc(&"零".repeat(MAX_BYTES)).is_err());
    }
}
