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

pub type PResult<T> = Result<T, Diagnostic>;

/// A source file with a line table, so spans stay plain byte offsets.
#[derive(Clone, Debug)]
pub struct SourceFile {
    pub path: String,
    pub text: String,
    /// Listed in `cute_add_test`: it may hold tests.
    pub is_test: bool,
    /// Test code shared by several test files: it has no tests of its own.
    pub is_helper: bool,
    line_starts: Vec<usize>,
}

impl SourceFile {
    pub fn new(path: impl Into<String>, text: String) -> SourceFile {
        let mut line_starts = vec![0];
        line_starts.extend(
            text.bytes()
                .enumerate()
                .filter(|(_, b)| *b == b'\n')
                .map(|(i, _)| i + 1),
        );
        SourceFile {
            path: path.into(),
            text,
            is_test: false,
            is_helper: false,
            line_starts,
        }
    }

    /// 1-based line number.
    pub fn line(&self, offset: usize) -> usize {
        self.line_starts.partition_point(|start| *start <= offset)
    }

    /// 1-based line and column; the column counts characters.
    pub fn position(&self, offset: usize) -> (usize, usize) {
        let line = self.line(offset);
        let start = self.line_starts[line - 1];
        let end = offset.min(self.text.len());
        (line, self.text.get(start..end).map_or(0, |s| s.chars().count()) + 1)
    }

    pub fn line_start(&self, line: usize) -> usize {
        self.line_starts.get(line - 1).copied().unwrap_or(self.text.len())
    }

    pub fn line_text(&self, line: usize) -> &str {
        let start = self.line_start(line);
        self.text[start..].lines().next().unwrap_or("")
    }

    pub fn render(&self, diag: &Diagnostic) -> String {
        let (line, col) = self.position(diag.span.start);
        let text = self.line_text(line);
        let gutter = " ".repeat(line.to_string().len());
        let pad: String = text
            .chars()
            .take(col - 1)
            .map(|c| if c == '\t' { '\t' } else { ' ' })
            .collect();
        let room = text.chars().count().saturating_sub(col - 1).max(1);
        let width = self
            .text
            .get(diag.span.start..diag.span.end)
            .map_or(1, |s| s.chars().count())
            .clamp(1, room);
        format!(
            "{}:{line}:{col}: error: {}\n  {line} | {text}\n  {gutter} | {pad}{}\n",
            self.path,
            diag.message,
            "^".repeat(width)
        )
    }
}
