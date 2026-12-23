//! Command-line options: `--version`, `--help` and `--hide <segments>`.

use std::ffi::OsString;

/// A segment `--hide` can leave out: its name, what it is for `--help`, and
/// its field in `Hidden`.
type Segment = (&'static str, &'static str, fn(&mut Hidden) -> &mut bool);

/// Every segment, in display order. This is the one list to extend.
const SEGMENTS: [Segment; 12] = [
    ("size", "the model's context window size", |h| &mut h.size),
    ("effort", "the effort level", |h| &mut h.effort),
    ("fast", "the fast mode tag", |h| &mut h.fast),
    ("style", "the output style", |h| &mut h.style),
    ("context", "the context usage bar", |h| &mut h.context),
    (
        "window",
        "only the auto-compact window after the bar",
        |h| &mut h.window,
    ),
    ("cost", "the session cost", |h| &mut h.cost),
    (
        "plan",
        "the subscription plan, and skips reading Claude Code's config",
        |h| &mut h.plan,
    ),
    (
        "limits",
        "the 5h / 7d rate limits, with their countdowns",
        |h| &mut h.limits,
    ),
    ("resets", "only the rate-limit countdowns", |h| {
        &mut h.resets
    }),
    ("dir", "the working directory", |h| &mut h.dir),
    ("git", "the git branch, and skips running git", |h| {
        &mut h.git
    }),
];

/// Which segments to leave out; everything is shown by default.
#[derive(Debug, Default, PartialEq, Clone, Copy)]
pub struct Hidden {
    /// The model's context window size; `context` is the usage bar
    pub size: bool,
    pub effort: bool,
    pub fast: bool,
    pub style: bool,
    /// The usage bar, and the auto-compact window with it
    pub context: bool,
    pub window: bool,
    pub cost: bool,
    pub plan: bool,
    /// The 5h / 7d percentages, and their countdowns with them
    pub limits: bool,
    pub resets: bool,
    pub dir: bool,
    pub git: bool,
}

impl Hidden {
    /// Hides the segment called `name`, ignoring case; false if there is no
    /// such segment.
    fn hide(&mut self, name: &str) -> bool {
        match SEGMENTS.iter().find(|(n, ..)| n.eq_ignore_ascii_case(name)) {
            Some((.., field)) => {
                *field(self) = true;
                true
            }
            None => false,
        }
    }
}

#[derive(Debug, PartialEq)]
pub enum Command {
    Version,
    Help,
    /// Render the status line. Warnings go to stderr: a mistake in the
    /// arguments mustn't blank the status line.
    Run {
        hidden: Hidden,
        warnings: Vec<String>,
    },
}

/// Parses the arguments after the program name. `--hide` takes a
/// comma-separated list, as `--hide a,b` or `--hide=a,b`, and may repeat.
pub fn parse(args: impl IntoIterator<Item = OsString>) -> Command {
    let mut hidden = Hidden::default();
    let mut warnings = Vec::new();
    let mut args = args.into_iter().peekable();

    while let Some(arg) = args.next() {
        let list = match arg.to_str() {
            Some("--version") => return Command::Version,
            Some("--help") => return Command::Help,
            // A following flag isn't a list: leave it to be read as a flag
            Some("--hide") => {
                match args.next_if(|next| !next.to_string_lossy().starts_with("--")) {
                    Some(list) => list,
                    None => {
                        warnings.push("--hide needs a list of segments".to_string());
                        continue;
                    }
                }
            }
            Some(arg) if arg.starts_with("--hide=") => OsString::from(&arg["--hide=".len()..]),
            _ => {
                warnings.push(format!("unknown argument {arg:?}"));
                continue;
            }
        };

        let list = list.to_string_lossy();
        for name in list.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            if !hidden.hide(name) {
                warnings.push(format!("unknown segment {name:?} in --hide"));
            }
        }
    }

    Command::Run { hidden, warnings }
}

pub fn help() -> String {
    let segments: String = SEGMENTS
        .iter()
        .map(|(name, about, _)| format!("    {name:<9}{about}\n"))
        .collect();
    format!(
        "\
A Claude Code status line. Reads the session JSON on stdin and prints the status line.

Usage: claude-code-statusline [--hide <segments>]...

Options:
  --hide <segments>  Leave out segments, comma-separated: --hide a,b or --hide=a,b.
                     May repeat. Names ignore case; unknown ones warn on stderr.
  --version          Print the version
  --help             Print this help

Segments:
{segments}"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(args: &[&str]) -> Command {
        parse(args.iter().map(OsString::from))
    }

    fn hidden(args: &[&str]) -> Hidden {
        match run(args) {
            Command::Run { hidden, warnings } => {
                assert_eq!(warnings, Vec::<String>::new());
                hidden
            }
            other => panic!("expected Run, got {other:?}"),
        }
    }

    #[test]
    fn no_arguments_hide_nothing() {
        assert_eq!(hidden(&[]), Hidden::default());
    }

    #[test]
    fn hide_takes_a_list_in_either_form_and_repeats() {
        let expected = Hidden {
            cost: true,
            git: true,
            resets: true,
            ..Hidden::default()
        };
        assert_eq!(hidden(&["--hide", "cost,git", "--hide=resets"]), expected);
        assert_eq!(
            hidden(&["--hide", " cost , ,git,", "--hide", "resets"]),
            expected
        );
    }

    #[test]
    fn every_listed_segment_can_be_hidden() {
        let names: Vec<&str> = SEGMENTS.iter().map(|(name, ..)| *name).collect();
        let all = hidden(&["--hide", &names.join(",")]);
        assert_eq!(
            all,
            Hidden {
                size: true,
                effort: true,
                fast: true,
                style: true,
                context: true,
                window: true,
                cost: true,
                plan: true,
                limits: true,
                resets: true,
                dir: true,
                git: true,
            }
        );
    }

    #[test]
    fn mistakes_warn_but_still_run() {
        let Command::Run { hidden, warnings } =
            run(&["--hide", "cots,cost", "--verbose", "--hide"])
        else {
            panic!("expected Run");
        };
        assert_eq!(
            hidden,
            Hidden {
                cost: true,
                ..Hidden::default()
            }
        );
        assert_eq!(
            warnings,
            [
                r#"unknown segment "cots" in --hide"#,
                r#"unknown argument "--verbose""#,
                "--hide needs a list of segments",
            ]
        );
    }

    #[test]
    fn names_ignore_case() {
        let expected = Hidden {
            cost: true,
            git: true,
            ..Hidden::default()
        };
        assert_eq!(hidden(&["--hide", "Cost,GIT"]), expected);
    }

    #[test]
    fn version_and_help_win() {
        assert_eq!(run(&["--version"]), Command::Version);
        assert_eq!(run(&["--hide", "cost", "--help"]), Command::Help);
        // A bare --hide doesn't swallow the flag after it
        assert_eq!(run(&["--hide", "--version"]), Command::Version);
        assert_eq!(run(&["--hide", "--help"]), Command::Help);
    }

    #[test]
    fn help_lists_every_segment() {
        let help = help();
        for (name, about, _) in SEGMENTS {
            assert!(help.contains(&format!("{name:<9}{about}")), "{name}");
        }
    }
}
