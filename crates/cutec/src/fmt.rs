//! `cutec fmt`: indentation and spacing. Line breaks and the alignment of
//! trailing comments stay as written.

use crate::ast::Span;
use crate::diag::{Diagnostic, PResult};
use crate::lexer::{Lexer, Tok};

/// A token or comment, with the line numbers it covers.
struct Piece<'a> {
    text: &'a str,
    /// `None` for comments.
    tok: Option<Tok>,
    line: usize,
    end_line: usize,
    span: Span,
    /// The newline before it ends a statement, so it does not continue the
    /// expression on the line above.
    starts_statement: bool,
    /// The `assert` of an assertion: what follows it starts an expression.
    asserts: bool,
}

/// Keywords after which an expression or name starts.
const OPENERS: &[&str] = &[
    "if", "else", "for", "in", "while", "return", "match", "let", "var", "fn", "await", "import", "struct", "enum",
    "class", "object", "extern", "async", "prop", "on", "as", "slot", "owned", "child", "weak", "override", "private",
];

type Tokens = Vec<(Tok, Span)>;

/// Tokens without newlines, and comments.
fn tokens(text: &str) -> PResult<(Tokens, Vec<Span>)> {
    let mut lexer = Lexer::new(text, 0);
    let tokens = lexer.tokenize()?;
    let significant = tokens.into_iter().filter(|t| !matches!(t.tok, Tok::Newline | Tok::Eof));
    Ok((significant.map(|t| (t.tok, t.span)).collect(), lexer.comments))
}

/// Offsets of the tokens that follow a newline which ends a statement.
fn statement_starts(text: &str) -> PResult<Vec<usize>> {
    let tokens = Lexer::new(text, 0).tokenize()?;
    let pairs = tokens.windows(2);
    let after_newline = pairs.filter(|w| matches!(w[0].tok, Tok::Newline));
    Ok(after_newline.map(|w| w[1].span.start).collect())
}

pub fn format(text: &str) -> PResult<String> {
    let (toks, comments) = tokens(text)?;
    let starts: Vec<usize> = std::iter::once(0)
        .chain(text.match_indices('\n').map(|(i, _)| i + 1))
        .collect();
    let line_of = |offset: usize| starts.partition_point(|s| *s <= offset) - 1;
    let piece = |span: Span, tok: Option<Tok>| Piece {
        text: text[span.start..span.end].trim_end(),
        tok,
        line: line_of(span.start),
        end_line: line_of(span.end.saturating_sub(1).max(span.start)),
        span,
        starts_statement: false,
        asserts: false,
    };
    let mut pieces: Vec<Piece> = toks.iter().map(|(t, s)| piece(*s, Some(t.clone()))).collect();
    pieces.extend(comments.iter().map(|s| piece(*s, None)));
    pieces.sort_by_key(|p| p.span.start);
    let statements = statement_starts(text)?;
    for p in &mut pieces {
        p.starts_statement = statements.binary_search(&p.span.start).is_ok();
    }

    for i in 0..pieces.len() {
        pieces[i].asserts = is_assert(text, &pieces, i);
    }

    let out = Printer::default().run(text, &pieces);
    // A formatter must never change a program: compare what the parser sees.
    let kinds = |list: &[(Tok, Span)]| list.iter().map(|(t, _)| t.clone()).collect::<Vec<_>>();
    match tokens(&out) {
        Ok((again, kept)) if kinds(&again) == kinds(&toks) && kept.len() == comments.len() => Ok(out),
        // A syntax error is the usual reason, and the better message.
        _ => Err(crate::parser::parse(text, 0).err().unwrap_or(Diagnostic::new(
            "formatting this file would change its meaning; it was left as it is",
            Span {
                file: 0,
                start: 0,
                end: 0,
            },
        ))),
    }
}

#[derive(Default)]
struct Printer {
    out: String,
    /// For each open bracket, the indentation level of the line it is on, so
    /// that brackets opened on one line indent once: `f(|x| {`.
    open: Vec<usize>,
    /// Level of the line being printed, without that of a continuation.
    level: usize,
    /// Open `<` of type arguments.
    generics: usize,
    in_closure_params: bool,
    /// Column of the last comment that shared its line with code: as written,
    /// and as printed.
    comment_column: Option<(usize, usize)>,
}

/// `assert cond` at the start of a statement, written with a space: not the
/// call `assert(x)` or a variable of that name.
fn is_assert(text: &str, pieces: &[Piece], i: usize) -> bool {
    let p = &pieces[i];
    let word = matches!(&p.tok, Some(Tok::Ident(n)) if n == "assert");
    // `_ => assert !done` starts a statement too.
    let opener = |b: &Piece| is(b, "{") || is(b, ";") || is(b, "=>");
    let first = p.starts_statement || i == 0 || opener(&pieces[i - 1]);
    let Some(next) = pieces.get(i + 1) else { return false };
    let apart = p.span.end < next.span.start && p.line == next.line;
    let operand = match &next.tok {
        // `assert - 1` subtracts from a variable; `assert -x` checks `-x`.
        // The parser reads `assert ! x` as an assertion.
        Some(Tok::Punct("!")) => true,
        Some(Tok::Punct("-")) => !text[next.span.end..].starts_with(char::is_whitespace),
        Some(Tok::Punct(t)) => matches!(*t, "(" | "[" | "|" | "||"),
        _ => false,
    };
    word && first && apart && operand
}

fn column(text: &str, offset: usize) -> usize {
    let start = text[..offset].rfind('\n').map_or(0, |i| i + 1);
    text[start..offset].chars().count()
}

fn is(p: &Piece, text: &str) -> bool {
    matches!(p.tok, Some(Tok::Punct(t)) if t == text)
}

/// Ends an operand, so a following `-` or `|` is a binary operator.
fn is_operand(p: &Piece) -> bool {
    match &p.tok {
        Some(Tok::Ident(_)) if p.asserts => false,
        Some(Tok::Ident(name)) => !OPENERS.contains(&name.as_str()),
        Some(Tok::Int(_) | Tok::Float(_) | Tok::Str(_)) => true,
        Some(Tok::Punct(t)) => matches!(*t, ")" | "]" | "}" | "?" | "!"),
        _ => false,
    }
}

/// `pieces[i]` comes after an operand of its own expression.
fn follows_operand(pieces: &[Piece], i: usize) -> bool {
    !pieces[i].starts_statement && i.checked_sub(1).is_some_and(|b| is_operand(&pieces[b]))
}

impl Printer {
    fn run(mut self, text: &str, pieces: &[Piece]) -> String {
        let mut previous_line = 0;
        for (i, p) in pieces.iter().enumerate() {
            let before = i.checked_sub(1).map(|b| &pieces[b]);
            let starts_line = before.is_none_or(|b| p.line > b.end_line);
            if starts_line {
                if before.is_some() {
                    self.out.push('\n');
                    // At most one blank line, and none right inside braces.
                    let after_open = before.is_some_and(|b| is(b, "{"));
                    if p.line > previous_line + 1 && !after_open && !is(p, "}") {
                        self.out.push('\n');
                    }
                }
                // A comment below a trailing comment continues it.
                let below = self.comment_column.filter(|(old, _)| {
                    p.tok.is_none() && before.is_some_and(|b| b.tok.is_none()) && *old == column(text, p.span.start)
                });
                let indent = self.indent(pieces, i);
                let width = below.map_or(4 * indent, |(_, new)| new);
                self.out.push_str(&" ".repeat(width));
            } else if let Some(b) = before {
                let gap = &text[b.span.end.min(p.span.start)..p.span.start];
                if p.tok.is_none() || b.tok.is_none() {
                    // Comments keep their alignment.
                    self.out.push_str(if gap.is_empty() { " " } else { gap });
                    if p.tok.is_none() {
                        self.comment_column = Some((column(text, p.span.start), column(&self.out, self.out.len())));
                    }
                } else if self.space(pieces, i, !gap.is_empty()) {
                    self.out.push(' ');
                }
            }
            self.track(pieces, i);
            self.out.push_str(p.text);
            previous_line = p.end_line;
        }
        if !self.out.is_empty() {
            self.out.push('\n');
        }
        self.out
    }

    /// Sets the level of the line that `pieces[i]` starts and returns its
    /// indentation.
    fn indent(&mut self, pieces: &[Piece], i: usize) -> usize {
        let closers = pieces[i..]
            .iter()
            .take_while(|p| p.line == pieces[i].line && (is(p, "}") || is(p, ")") || is(p, "]")))
            .count();
        // A line that closes brackets goes back to where the outermost of them
        // was opened, also when more follows: `}, 1)`.
        self.level = match closers {
            0 => self.open.last().map_or(0, |level| level + 1),
            n => self.open.get(self.open.len().saturating_sub(n)).copied().unwrap_or(0),
        };
        let leads = |op| is(&pieces[i], op) && follows_operand(pieces, i);
        let continues = is(&pieces[i], ".") || is(&pieces[i], "?.") || leads("&&") || leads("||") || leads("??") || {
            let last = pieces[..i].iter().rev().find(|p| p.tok.is_some());
            last.is_some_and(|p| {
                matches!(p.tok, Some(Tok::Punct(t)) if matches!(
                    t,
                    "+" | "-" | "*" | "/" | "%" | "&&" | "||" | "??" | "==" | "!=" | "=" | "<=" | ">=" | "+=" | "=>"
                )) && closers == 0
            })
        };
        self.level + usize::from(continues)
    }

    fn track(&mut self, pieces: &[Piece], i: usize) {
        let p = &pieces[i];
        let Some(Tok::Punct(t)) = &p.tok else { return };
        match *t {
            "(" | "[" | "{" => self.open.push(self.level),
            ")" | "]" | "}" => {
                self.open.pop();
            }
            "<" if self.opens_generics(pieces, i) => self.generics += 1,
            ">" if self.generics > 0 => self.generics -= 1,
            "|" if self.in_closure_params => self.in_closure_params = false,
            "|" if !follows_operand(pieces, i) => self.in_closure_params = true,
            _ => {}
        }
    }

    /// `Set<T>`, `Stack<Int>(...)`, `fn first<T>` and `empty<Int>()`, not
    /// `a < b`: the `<` sits on the name, and a lower-case name is being
    /// declared or its type arguments are followed by `(`.
    fn opens_generics(&self, pieces: &[Piece], i: usize) -> bool {
        let Some(b) = pieces[..i].last() else { return false };
        let Some(Tok::Ident(name)) = &b.tok else { return false };
        if b.span.end != pieces[i].span.start {
            return false;
        }
        let declared = i >= 2 && matches!(&pieces[i - 2].tok, Some(Tok::Ident(w)) if w == "fn");
        declared || name.starts_with(|c: char| c.is_ascii_uppercase()) || closes_before_call(&pieces[i..])
    }

    /// Whether a space goes before `pieces[i]`, which follows another token.
    fn space(&self, pieces: &[Piece], i: usize, had_space: bool) -> bool {
        let (b, p) = (&pieces[i - 1], &pieces[i]);
        let left_is_infix = follows_operand(pieces, i - 1);
        let left = match &b.tok {
            Some(Tok::Punct(t)) => *t,
            _ => "",
        };
        let right = match &p.tok {
            Some(Tok::Punct(t)) => *t,
            _ => "",
        };
        // After `.` a keyword is the name of a member: `item.child(0)`.
        let member = i >= 2 && matches!(pieces[i - 2].tok, Some(Tok::Punct("." | "?.")));
        // Prefix operators sit on their operand.
        let prefix = matches!(left, "-" | "!") && !left_is_infix;
        if prefix {
            return false;
        }
        if left == "!" && right != "." && right != "?." {
            // `a! + b` needs the space, `a!)` does not.
            return !matches!(right, ")" | "]" | "," | "!" | "[" | "(" | ":");
        }
        if left == "|" {
            // After the parameters: `|x| x`. Inside: `|x`. Flags: `a | b`.
            let closes = !self.in_closure_params && left_is_infix;
            return closes || !left_is_infix && !self.in_closure_params;
        }
        if right == "|" {
            return !self.in_closure_params && !matches!(left, "(" | "[");
        }
        match (left, right) {
            ("(" | "[" | "." | "?." | "@" | ".." | "..=", _) => false,
            _ if right == "(" && matches!(&b.tok, Some(Tok::Ident(w)) if w == "fn") => false,
            (_, ")" | "]" | "," | "." | "?." | "?" | ".." | "..=" | ";") => false,
            (_, "!") => !is_operand(b),
            ("{", "}") => false,
            (_, ":") => false,
            ("<", _) if self.generics > 0 => false,
            (_, "<") if self.opens_generics(pieces, i) => false,
            (_, ">") if self.generics > 0 => false,
            (">", "(") => had_space,
            (_, "(") => !is_operand(b) && !member,
            (_, "[") => !is_operand(b) && !member || left == "}",
            _ => true,
        }
    }
}

/// Whether the `<` that starts `pieces` is matched by a `>` that a `(`
/// follows, with nothing but types between them.
fn closes_before_call(pieces: &[Piece]) -> bool {
    let mut depth = 0usize;
    // Comments say nothing about it.
    let mut tokens = pieces.iter().filter(|p| p.tok.is_some());
    while let Some(piece) = tokens.next() {
        match &piece.tok {
            Some(Tok::Punct("<")) => depth += 1,
            Some(Tok::Punct(">")) => {
                depth -= 1;
                if depth == 0 {
                    return matches!(tokens.next().map(|p| &p.tok), Some(Some(Tok::Punct("("))));
                }
            }
            Some(Tok::Ident(_) | Tok::Punct("," | "." | "?" | "[" | "]" | ":" | "(" | ")" | "->")) => {}
            _ => return false,
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::format;

    fn check(input: &str, want: &str) {
        let got = format(input).unwrap_or_else(|d| panic!("{}", d.message));
        assert_eq!(got, want);
        assert_eq!(format(&got).unwrap_or_default(), got, "not stable");
    }

    #[test]
    fn assertion_in_a_match_arm_keeps_its_space() {
        check(
            "test \"arm\" {\n    match x {\n        _ => assert !(x == null)\n    }\n}\n",
            "test \"arm\" {\n    match x {\n        _ => assert !(x == null)\n    }\n}\n",
        );
    }

    #[test]
    fn long_and_raw_strings_keep_their_text() {
        check(
            "fn f() {\nlet a=\"\"\"\n   x  {1+1}\n     y\n   \"\"\"\n  let b=r\"\\d  +\"\n}\n",
            "fn f() {\n    let a = \"\"\"\n   x  {1+1}\n     y\n   \"\"\"\n    let b = r\"\\d  +\"\n}\n",
        );
    }

    #[test]
    fn spacing() {
        check(
            "fn f( a:Int,b :[String]=[] )->Int{\nlet x=-a*2+ b [0] .length( )\n  return  x\n}",
            "fn f(a: Int, b: [String] = []) -> Int {\n    let x = -a * 2 + b[0].length()\n    return x\n}\n",
        );
        check(
            "fn first<T>( x:T )->T{x}\nfn f<K:Hashable,V:Printable+Equatable>(){}\nlet a=empty<[Int],Box<String?>>( )\nlet b=f(x < y,y > (z))",
            "fn first<T>(x: T) -> T { x }\nfn f<K: Hashable, V: Printable + Equatable>() {}\nlet a = empty<[Int], Box<String?>>()\nlet b = f(x < y, y > (z))\n",
        );
        check(
            "let s=Stack<Int>( )\nlet t=a<b",
            "let s = Stack<Int>()\nlet t = a < b\n",
        );
        check(
            "xs.map( |a,b|a-b )\nlet c=|x:Int|{-x}",
            "xs.map(|a, b| a - b)\nlet c = |x: Int| { -x }\n",
        );
        check(
            "f.open(A.B|A.C)\nlet m:[String:Int]=[:]",
            "f.open(A.B | A.C)\nlet m: [String: Int] = [:]\n",
        );
        check("if !a&&b!=null{x!.y( )}", "if !a && b != null { x!.y() }\n");
        check("for i in 0 .. 4{ }\nlet r=g()?", "for i in 0..4 {}\nlet r = g()?\n");
        check("a.child ( 0 )\nb?.object [1]", "a.child(0)\nb?.object[1]\n");
        check(
            "let a = keep<fn(Int)->Int>(xs)\nlet b = keep<(fn())?>(xs)",
            "let a = keep<fn(Int) -> Int>(xs)\nlet b = keep<(fn())?>(xs)\n",
        );
    }

    #[test]
    fn tests_and_assertions() {
        check(
            "setup{ }\n@timeout(10)  async test \"a\"{\nassert !done\n  assert -x<0,\"n\"\nassert (a)==b\nassert [1]==xs\nassert stops(\"m\"){f( )}\n}",
            "setup {}\n@timeout(10) async test \"a\" {\n    assert !done\n    assert -x < 0, \"n\"\n    assert (a) == b\n    assert [1] == xs\n    assert stops(\"m\") { f() }\n}\n",
        );
        check(
            "test async fn f( ){ }\ntest fn g( ) {}",
            "test async fn f() {}\ntest fn g() {}\n",
        );
        // The call and the variable of that name stay what they are.
        check(
            "assert(x)\nassert [0]=1\nassert - 1",
            "assert(x)\nassert [0] = 1\nassert - 1\n",
        );
        check("assert ! x", "assert !x\n");
    }

    #[test]
    fn prefix_operators_that_start_a_line() {
        let block = "fn f(n: Int) -> Int {\n    if n > 0 {\n        print(\"a\")\n    }\n";
        for last in ["-1", "-n", "!done", "(n - 1)", "[-1]", "|x| -x"] {
            let program = format!("{block}    {last}\n}}\n");
            check(&program, &program);
        }
        // After the name on the line above, the newline ends the statement.
        check("a\n- 1", "a\n-1\n");
        check("x!\n// why\n! done", "x!\n// why\n!done\n");
        // Still binary: on one line, after the operator, and inside brackets.
        check("let b = a-1", "let b = a - 1\n");
        check("let b = a -\n1", "let b = a -\n    1\n");
        check("f(a\n-1)", "f(a\n    - 1)\n");
    }

    #[test]
    fn indentation_and_blank_lines() {
        check(
            "fn f() {\n\n\nlet a = g(|x| {\nx\n})\n\n\n\nlet b = a\n.c()\n}\n",
            "fn f() {\n    let a = g(|x| {\n        x\n    })\n\n    let b = a\n        .c()\n}\n",
        );
    }

    #[test]
    fn arguments_after_a_closure() {
        let program =
            "run(|x| {\n    x\n}, 1)\nrun(|x| {\n    x\n}, |y| {\n    y\n})\nlet a = f([\n    1,\n], {\n    2\n}, 3)\n";
        check(program, program);
        check(
            "g(a,\nh(|y| {\ny\n}, 1),\n2)",
            "g(a,\n    h(|y| {\n        y\n    }, 1),\n    2)\n",
        );
    }

    #[test]
    fn function_types() {
        check(
            "fn f(g:fn ( Int,Int )->Bool,@stored h:async fn( )->Int?)->( fn( ) )?{\nlet m:[String:fn(fn())->fn()]=[:]\nlet s=Stack<fn(Int)>( )\n}",
            "fn f(g: fn(Int, Int) -> Bool, @stored h: async fn() -> Int?) -> (fn())? {\n    let m: [String: fn(fn()) -> fn()] = [:]\n    let s = Stack<fn(Int)>()\n}\n",
        );
    }

    /// Only a `<` that sits on a lower-case name starts type arguments.
    #[test]
    fn type_arguments_around_comments() {
        check(
            "let a = id< // c\nInt>(1)\nlet b = id<Int /* d */>(2)\nlet c = id<Int> /* e */ (3)",
            "let a = id< // c\nInt>(1)\nlet b = id<Int /* d */ >(2)\nlet c = id<Int> /* e */ (3)\n",
        );
    }

    #[test]
    fn comments_and_strings_are_kept() {
        check(
            "let a=1      // aligned\n  /* x\n  y */\nlet s=\"{ a+1 }  \"",
            "let a = 1      // aligned\n/* x\n  y */\nlet s = \"{ a+1 }  \"\n",
        );
        check(
            "f( )  // one\n      // two\n // three",
            "f()  // one\n     // two\n// three\n",
        );
        check("", "");
    }
}
