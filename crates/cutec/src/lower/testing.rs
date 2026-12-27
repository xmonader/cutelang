//! Test code: `assert`, `assert stops`, and where they may appear.

use super::*;

/// An `assert` outside test code. A failed one throws, and Qt does not let an
/// exception pass through its event loop.
pub(super) const ASSERT_PLACE: &str =
    "`assert` works only in `test`, `setup`, `cleanup` and `test fn`: Qt cannot unwind through a handler";

const STORED_PLACE: &str =
    "`assert` cannot be in a stored closure: it may run from a handler, and Qt cannot unwind through one";

/// The comparison at the top of an `assert`, whose operands are printed when
/// it fails.
pub(super) struct Comparison {
    at: Span,
    /// C++ expressions for the text of the two values.
    operands: Option<[String; 2]>,
}

impl Lowerer<'_> {
    /// Whether the comparison at `span` is the one an `assert` shows.
    pub(super) fn is_shown(&self, span: Span) -> bool {
        let wanted = |c: &Comparison| c.at == span && c.operands.is_none();
        self.comparison.as_ref().is_some_and(wanted)
    }

    /// Stores both operands of a shown comparison, so that each is evaluated
    /// once, left to right, and can be printed. `None` stands for `null`.
    pub(super) fn show(&mut self, show: bool, left: Option<&mut Val>, right: Option<&mut Val>) {
        if !show {
            return;
        }
        let mut text = |val: Option<&mut Val>| match val {
            Some(val) => {
                self.spill(val);
                format!("cute::test::repr({})", val.code)
            }
            None => "QStringLiteral(\"null\")".to_string(),
        };
        let operands = [text(left), text(right)];
        if let Some(comparison) = &mut self.comparison {
            comparison.operands = Some(operands);
        }
    }

    /// `"file", line` of the `.cute` source, as C++ arguments.
    pub(crate) fn location(&self, at: Span) -> String {
        let file = &self.sym.files[at.file];
        format!("{}, {}", quote(&file.path), file.line(at.start))
    }

    /// The source of an expression on one line.
    fn source(&self, at: Span) -> String {
        let text = &self.sym.files[at.file].text[at.start..at.end];
        text.lines().map(str::trim).collect::<Vec<_>>().join(" ")
    }

    pub(super) fn assert_stmt(&mut self, cond: &Expr, note: Option<&Expr>, span: Span) {
        if !self.ctx.may_assert {
            let place = if self.ctx.in_stored { STORED_PLACE } else { ASSERT_PLACE };
            self.error(place, span);
        }
        let outer = self.comparison.take();
        self.comparison = matches!(cond.kind, ExprKind::Binary(..)).then_some(Comparison {
            at: cond.span,
            operands: None,
        });
        let val = self.expr_as(cond, &Ty::Bool);
        let operands = std::mem::replace(&mut self.comparison, outer).and_then(|c| c.operands);
        let message = qstring(&format!("assert {}", self.source(cond.span)));
        let location = self.location(span);
        self.emit(format!("if (!{}) {{", val.op()));
        // The note is only evaluated when the assertion fails.
        let note = match note {
            Some(note) => self.expr_as(note, &Ty::String).code,
            None => "QString()".to_string(),
        };
        let call = match operands {
            Some([left, right]) => format!("cute::test::fail_compare({message}, {note}, {left}, {right}, {location});"),
            None => format!("cute::test::fail_check({message}, {note}, {location});"),
        };
        self.emit(call);
        self.emit("}");
    }

    pub(super) fn assert_stops_stmt(&mut self, text: &Expr, body: &Block, span: Span) {
        if !self.ctx.may_assert {
            let place = if self.ctx.in_stored { STORED_PLACE } else { ASSERT_PLACE };
            self.error(place, span);
        }
        if self.ctx.in_stops {
            self.error("`assert stops` cannot be inside another one", span);
        }
        if self.ctx.in_fixture {
            self.error("`assert stops` belongs in a `test` or a `test fn`", span);
        }
        let text = self.expr_as(text, &Ty::String);
        let site = quote(&format!("{}:{}", span.file, span.start));
        let location = self.location(span);
        self.emit(format!("if (cute::test::stops({}, {site}, {location})) {{", text.code));
        // Only a second run of the test enters the block, and it ends there, so
        // nothing that the block moves or replaces is visible afterwards.
        let before = self.flow();
        self.ctx.in_stops = true;
        self.block(body, Sink::Discard);
        self.ctx.in_stops = false;
        self.set_flow(Some(before));
        self.emit("cute::test::survived();");
        self.emit("}");
    }
}
impl Lowerer<'_> {
    /// `Test.spy(obj.signal)`: takes a signal, which no declaration can say.
    pub(super) fn spy_call(&mut self, args: &[Arg], span: Span) -> Val {
        let signal = match args {
            [Arg { name: None, value }] => self.signal_operand(value),
            _ => None,
        };
        let Some((sender, signal)) = signal else {
            return self.fail("`Test.spy` takes a signal, as in `Test.spy(button.clicked)`", span);
        };
        self.use_type("Test");
        self.effects += 1;
        let code = if self.sym.is_interface(&signal.owner) {
            let name = &signal.name;
            format!("cute::test::Test::spy({sender}->cute_object(), {sender}->cute_signal_{name}())")
        } else {
            let class = self.use_type(&signal.owner);
            let reference = self.signal_ref(&signal.owner, &signal.name, &class);
            format!("cute::test::Test::spy({sender}, {reference})")
        };
        Val::new(code, Ty::Struct("SignalSpy".into()))
    }
}
