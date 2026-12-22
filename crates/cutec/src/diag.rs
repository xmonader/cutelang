use crate::ast::Span;

#[derive(Clone, Debug)]
pub struct Diagnostic {
    pub message: String,
    pub span: Span,
}

impl Diagnostic {
    pub fn new(message: impl Into<String>, span: Span) -> Diagnostic {
        Diagnostic {
            message: message.into(),
            span,
        }
    }
}

pub fn render(file: &str, src: &str, diag: &Diagnostic) -> String {
    let lines: Vec<&str> = src.split('\n').collect();
    let line_text = if diag.span.line >= 1 && diag.span.line <= lines.len() {
        lines[diag.span.line - 1].trim_end_matches('\r')
    } else {
        ""
    };
    let mut out = String::new();
    out.push_str(&format!(
        "{}:{}:{}: error: {}\n",
        file, diag.span.line, diag.span.col, diag.message
    ));
    out.push_str(&format!("  {} | {}\n", diag.span.line, line_text));
    let pad = " ".repeat(diag.span.col.saturating_sub(1));
    out.push_str(&format!(
        "  {} | {}^\n",
        " ".repeat(diag.span.line.to_string().len()),
        pad
    ));
    out
}
