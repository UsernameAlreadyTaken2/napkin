//! Interactive mode: an endless prompt that keeps every line as one growing note, so variables,
//! `prev`, `sum` and `avg` work as in the app.
//!
//! ```text
//! napkin                     start with an empty note (in a terminal)
//! napkin -i -f trip.numi     continue an existing note
//! ```
//!
//! In a terminal each result is printed right-aligned on the row just entered, as the app shows
//! it. Piped, the prompt reads lines from stdin and prints plain `= result` rows without colour.

use std::fs;
use std::io::{self, IsTerminal as _, Write};
use std::path::{Path, PathBuf};

use anyhow::Context as _;
use napkin_core::{Engine, LineResult};
use rustyline::DefaultEditor;
use rustyline::error::ReadlineError;

const PROMPT: &str = "› ";

/// Columns kept free between the input and a result printed on the same row.
const GAP: usize = 3;

/// Terminal width when it cannot be determined.
const FALLBACK_COLUMNS: usize = 80;

const HELP: &str = "\
Type a calculation per line; earlier lines stay in scope (variables, prev, sum, avg).
  :list         show the note with all results
  :undo         remove the last line
  :clear        start a new, empty note
  :save FILE    write the note as a .numi file
  :quit         leave (or Ctrl-D)";

/// A line starting with `:` that controls the prompt instead of being calculated.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Command<'a> {
    Quit,
    Help,
    List,
    Undo,
    Clear,
    Save(&'a Path),
    /// `:save` without a file name.
    SaveWithoutPath,
    Unknown(&'a str),
}

impl<'a> Command<'a> {
    /// The command in `input`, or `None` when it is a line to calculate.
    fn parse(input: &'a str) -> Option<Self> {
        let rest = input.trim().strip_prefix(':')?;
        let (name, argument) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
        let argument = argument.trim();
        Some(match name {
            "q" | "quit" | "exit" => Self::Quit,
            "h" | "help" | "?" => Self::Help,
            "l" | "list" => Self::List,
            "u" | "undo" => Self::Undo,
            "c" | "clear" => Self::Clear,
            "s" | "save" if argument.is_empty() => Self::SaveWithoutPath,
            "s" | "save" => Self::Save(Path::new(argument)),
            _ => Self::Unknown(name),
        })
    }
}

/// The lines typed so far, evaluated together as one document.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Note {
    lines: Vec<String>,
}

impl Note {
    /// A note continuing `document`; a final newline ends the last line.
    fn from_document(document: &str) -> Self {
        let document = document.strip_suffix('\n').unwrap_or(document);
        Self {
            lines: document.lines().map(str::to_owned).collect(),
        }
    }

    fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    /// The note as Napkin evaluates it, without a final newline.
    fn document(&self) -> String {
        self.lines.join("\n")
    }

    /// The note as saved to a `.numi` file, ending in a newline.
    fn file_contents(&self) -> String {
        let mut text = self.document();
        text.push('\n');
        text
    }
}

/// Where a result goes relative to the row the user just entered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Placement {
    /// On the input row, starting at this 1-based column so it ends at the right edge.
    SameRow { column: usize },
    /// On a row of its own below, when the input leaves no room.
    NextRow,
}

impl Placement {
    /// The placement of a result `result_width` wide after an input row `input_width` wide
    /// (prompt included) in a terminal `columns` wide.
    fn for_widths(columns: usize, input_width: usize, result_width: usize) -> Self {
        if input_width + GAP + result_width <= columns {
            Self::SameRow {
                column: columns - result_width + 1,
            }
        } else {
            Self::NextRow
        }
    }
}

/// ANSI styling, empty when the output is not a terminal.
#[derive(Debug, Clone, Copy)]
struct Paint {
    result: &'static str,
    error: &'static str,
    dim: &'static str,
    reset: &'static str,
}

impl Paint {
    const TERMINAL: Self = Self {
        result: "\x1b[1;32m",
        error: "\x1b[31m",
        dim: "\x1b[2m",
        reset: "\x1b[0m",
    };
    const PLAIN: Self = Self {
        result: "",
        error: "",
        dim: "",
        reset: "",
    };
}

/// The prompt's output side: styling and whether results may move the cursor.
#[derive(Debug, Clone, Copy)]
struct Screen {
    paint: Paint,
    /// Terminal width when results go on the input row; `None` when piped.
    columns: Option<usize>,
}

impl Screen {
    fn detect() -> Self {
        if io::stdout().is_terminal() && io::stdin().is_terminal() {
            let columns =
                terminal_size::terminal_size().map_or(FALLBACK_COLUMNS, |(width, _)| usize::from(width.0));
            Self {
                paint: Paint::TERMINAL,
                columns: Some(columns),
            }
        } else {
            Self {
                paint: Paint::PLAIN,
                columns: None,
            }
        }
    }
}

/// Runs the prompt until `:quit` or end of input. `initial` is a document to continue.
pub(crate) fn run(engine: &Engine, initial: Option<&str>, out: &mut impl Write) -> anyhow::Result<()> {
    let mut note = initial.map(Note::from_document).unwrap_or_default();
    let mut editor = DefaultEditor::new().context("could not start the line editor")?;
    let history = history_path();
    if let Some(path) = &history {
        // A missing history file on the first run is expected.
        let _ = editor.load_history(path);
    }
    let screen = Screen::detect();
    let Paint { dim, reset, .. } = screen.paint;

    writeln!(
        out,
        "{dim}napkin interactive — :help for commands, Ctrl-D to quit{reset}"
    )?;
    if !note.is_empty() {
        write_note(engine, &note, screen.paint, out)?;
    }

    loop {
        out.flush()?;
        let line = match editor.readline(PROMPT) {
            Ok(line) => line,
            // Ctrl-C discards the current input, as in a shell.
            Err(ReadlineError::Interrupted) => continue,
            Err(ReadlineError::Eof) => break,
            Err(error) => return Err(error).context("could not read input"),
        };
        if !line.trim().is_empty() {
            let _ = editor.add_history_entry(line.trim());
        }
        match Command::parse(&line) {
            Some(Command::Quit) => break,
            Some(command) => run_command(engine, &mut note, &command, screen.paint, out)?,
            None => {
                let input_width = PROMPT.chars().count() + line.chars().count();
                note.lines.push(line);
                write_last_result(engine, &note, input_width, screen, out)?;
            }
        }
    }
    out.flush()?;

    if let Some(path) = &history {
        if let Some(dir) = path.parent() {
            let _ = fs::create_dir_all(dir);
        }
        let _ = editor.save_history(path);
    }
    Ok(())
}

fn run_command(
    engine: &Engine,
    note: &mut Note,
    command: &Command<'_>,
    paint: Paint,
    out: &mut impl Write,
) -> io::Result<()> {
    let Paint {
        error, dim, reset, ..
    } = paint;
    match command {
        Command::Quit => Ok(()),
        Command::Help => writeln!(out, "{HELP}"),
        Command::List => write_note(engine, note, paint, out),
        Command::Undo => {
            note.lines.pop();
            write_note(engine, note, paint, out)
        }
        Command::Clear => {
            note.lines.clear();
            writeln!(out, "{dim}new note{reset}")
        }
        Command::Save(path) => match fs::write(path, note.file_contents()) {
            Ok(()) => writeln!(out, "{dim}saved {}{reset}", path.display()),
            Err(cause) => writeln!(out, "{error}could not save {}: {cause}{reset}", path.display()),
        },
        Command::SaveWithoutPath => writeln!(out, "{error}:save needs a file name{reset}"),
        Command::Unknown(name) => {
            writeln!(out, "{error}unknown command :{name}; :help lists them{reset}")
        }
    }
}

/// Prints the result of the note's last line, beside it when the screen allows.
fn write_last_result(
    engine: &Engine,
    note: &Note,
    input_width: usize,
    screen: Screen,
    out: &mut impl Write,
) -> io::Result<()> {
    let results = engine.evaluate(&note.document());
    let Some(last) = results.last() else {
        return Ok(());
    };
    // On a row of its own a value reads `= 6`; an error is just its message.
    let (colour, marker, text) = match &last.result {
        LineResult::Value(answer) => (screen.paint.result, "= ", answer.text.as_str()),
        LineResult::Error(error) => (screen.paint.error, "", error.message()),
        LineResult::None => return Ok(()),
    };
    let reset = screen.paint.reset;
    let placement = screen.columns.map_or(Placement::NextRow, |columns| {
        Placement::for_widths(columns, input_width, text.chars().count())
    });
    match placement {
        // Back up to the input row, then jump to the column where the result ends at the edge.
        Placement::SameRow { column } => writeln!(out, "\x1b[1A\x1b[{column}G{colour}{text}{reset}"),
        Placement::NextRow => writeln!(out, "  {colour}{marker}{text}{reset}"),
    }
}

/// Prints the whole note with each result in a column right of the lines.
fn write_note(engine: &Engine, note: &Note, paint: Paint, out: &mut impl Write) -> io::Result<()> {
    if note.is_empty() {
        return writeln!(out, "{}(empty note){}", paint.dim, paint.reset);
    }
    let results = engine.evaluate(&note.document());
    let width = note
        .lines
        .iter()
        .map(|line| line.chars().count())
        .max()
        .unwrap_or(0);
    for (line, output) in note.lines.iter().zip(&results) {
        let pad = width - line.chars().count() + GAP;
        let (colour, text) = match &output.result {
            LineResult::Value(answer) => (paint.result, answer.text.as_str()),
            LineResult::Error(error) => (paint.error, error.message()),
            LineResult::None => {
                writeln!(out, "{line}")?;
                continue;
            }
        };
        writeln!(out, "{line}{:pad$}{colour}{text}{}", "", paint.reset)?;
    }
    Ok(())
}

fn history_path() -> Option<PathBuf> {
    dirs::data_dir().map(|dir| dir.join("napkin").join("history"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_lines_are_not_commands() {
        for input in ["20 inches in cm", "price = $10", "", "  ", "10:30 in Berlin"] {
            assert_eq!(Command::parse(input), None, "input {input:?}");
        }
    }

    #[test]
    fn commands_parse_by_long_and_short_name() {
        let cases = [
            (":q", Command::Quit),
            (":quit", Command::Quit),
            (":exit", Command::Quit),
            (":help", Command::Help),
            (":?", Command::Help),
            (":l", Command::List),
            ("  :list  ", Command::List),
            (":undo", Command::Undo),
            (":c", Command::Clear),
            (":save", Command::SaveWithoutPath),
            (":save   ", Command::SaveWithoutPath),
            (":save trip.numi", Command::Save(Path::new("trip.numi"))),
            (":s  my trip.numi ", Command::Save(Path::new("my trip.numi"))),
            (":frobnicate", Command::Unknown("frobnicate")),
        ];
        for (input, want) in cases {
            assert_eq!(Command::parse(input), Some(want), "input {input:?}");
        }
    }

    #[test]
    fn a_note_round_trips_through_its_file() {
        let note = Note::from_document("a = 2\n\na * 3\n");
        assert_eq!(note.lines, ["a = 2", "", "a * 3"]);
        assert_eq!(note.document(), "a = 2\n\na * 3");
        assert_eq!(Note::from_document(&note.file_contents()), note);
    }

    #[test]
    fn an_empty_document_is_an_empty_note() {
        assert!(Note::from_document("").is_empty());
        assert!(Note::from_document("\n").is_empty());
    }

    #[test]
    fn a_result_that_fits_ends_at_the_right_edge() {
        // 80 columns, 20 wide input, 7 wide result: columns 74 to 80.
        assert_eq!(
            Placement::for_widths(80, 20, 7),
            Placement::SameRow { column: 74 }
        );
    }

    #[test]
    fn a_result_needs_the_gap_to_share_the_row() {
        assert_eq!(
            Placement::for_widths(30, 20, 7),
            Placement::SameRow { column: 24 }
        );
        assert_eq!(Placement::for_widths(29, 20, 7), Placement::NextRow);
    }

    #[test]
    fn a_wrapped_input_puts_the_result_below() {
        assert_eq!(Placement::for_widths(60, 75, 5), Placement::NextRow);
    }
}
