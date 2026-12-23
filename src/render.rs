//! Turns the session JSON into the two status lines.

use serde_json::{Map, Value};

use crate::options::Hidden;

/// Parses stdin; anything that isn't a JSON object renders as empty input.
pub fn parse_input(raw: &[u8]) -> Value {
    match serde_json::from_slice::<Value>(raw) {
        Ok(value @ Value::Object(_)) => value,
        _ => Value::Object(Map::new()),
    }
}

/// A non-empty string at `pointer`, if there is one.
fn text<'a>(input: &'a Value, pointer: &str) -> Option<&'a str> {
    input
        .pointer(pointer)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
}

/// A finite number at `pointer`; missing, null or non-numeric values are skipped.
fn number(input: &Value, pointer: &str) -> Option<f64> {
    input
        .pointer(pointer)
        .and_then(Value::as_f64)
        .filter(|n| n.is_finite())
}

/// Whether `pointer` holds `true`; anything else, including a missing value, is false.
fn flag(input: &Value, pointer: &str) -> bool {
    input.pointer(pointer).and_then(Value::as_bool) == Some(true)
}

/// The session's working directory, or an empty string.
pub fn cwd(input: &Value) -> &str {
    text(input, "/workspace/current_dir")
        .or_else(|| text(input, "/cwd"))
        .unwrap_or("")
}

/// Colors `text`, dropping control characters first so a field such as a
/// directory name can't smuggle escape sequences into the terminal.
fn paint(code: u8, text: &str) -> String {
    let text: String = text.chars().filter(|c| !c.is_control()).collect();
    format!("\x1b[{code}m{text}\x1b[0m")
}

/// Formats an amount to cents, rounding half away from zero on its decimal
/// value rather than on the f64 approximation: 0.145 is stored as
/// 0.14499999…, which `{:.2}` would show as 0.14.
pub fn money(amount: f64) -> String {
    // Display gives the shortest decimal that reads back as the same f64 (so
    // the amount as Claude Code wrote it), and never uses exponent notation
    let text = amount.abs().to_string();
    let (int, frac) = text.split_once('.').unwrap_or((&text, ""));
    let mut digits: Vec<u8> = format!("{int}{frac:0<2.2}").into_bytes();

    if frac.as_bytes().get(2).is_some_and(|&d| d >= b'5') {
        // Carry the round-up through the digits, e.g. 9.995 -> 10.00
        match digits.iter().rposition(|&d| d != b'9') {
            Some(i) => {
                digits[i] += 1;
                digits[i + 1..].fill(b'0');
            }
            None => {
                digits.fill(b'0');
                digits.insert(0, b'1');
            }
        }
    }

    // A negative amount that rounds to zero shows as 0.00, not -0.00
    let sign = if amount < 0.0 && digits.iter().any(|&d| d != b'0') {
        "-"
    } else {
        ""
    };
    let digits = String::from_utf8(digits).expect("ASCII digits");
    let (int, cents) = digits.split_at(digits.len() - 2);
    format!("{sign}{int}.{cents}")
}

/// A token count the way Claude Code writes window sizes: `200k`, `1M`, `1.5M`.
/// None when it rounds to nothing.
fn tokens(count: f64) -> Option<String> {
    let thousands = (count / 1_000.0).round();
    if thousands < 1.0 {
        None
    } else if thousands < 1_000.0 {
        Some(format!("{thousands}k"))
    } else {
        // Display drops a zero fraction, so 1.0 shows as 1
        Some(format!("{}M", (thousands / 100.0).round() / 10.0))
    }
}

/// Input tokens in the context as of the last response, cached ones included:
/// what `used_percentage` counts. `total_input_tokens` holds the same sum, but
/// was a running total for the session before Claude Code 2.1.132.
fn context_tokens(input: &Value) -> f64 {
    [
        "input_tokens",
        "cache_creation_input_tokens",
        "cache_read_input_tokens",
    ]
    .iter()
    .filter_map(|name| number(input, &format!("/context_window/current_usage/{name}")))
    .sum()
}

/// The auto-compact window, when it's smaller than the model's context `size`.
/// Claude Code doesn't send it, only the tokens `used` and the whole-number
/// percentage of the window they fill. Rounding leaves a range of windows that
/// fit, so this takes the roundest one, as windows are set to round numbers.
/// None while the range still reaches `size` or holds several multiples of 100k.
fn compact_window(used: f64, pct: i64, size: f64) -> Option<f64> {
    // From 100% the percentage may be capped, and says nothing about the window
    if used <= 0.0 || !(1..100).contains(&pct) {
        return None;
    }
    let pct = pct as f64;
    let low = used * 100.0 / (pct + 0.5);
    let high = used * 100.0 / (pct - 0.5);
    if high >= size || (high / 100_000.0).floor() - (low / 100_000.0).ceil() >= 1.0 {
        return None;
    }
    let estimate = used * 100.0 / pct;
    [100_000.0, 50_000.0, 10_000.0]
        .into_iter()
        .map(|step| (estimate / step).round() * step)
        .find(|window| (low..=high).contains(window))
        .or(Some(estimate))
}

/// Replaces the home directory with `~`. Paths are case-insensitive only on
/// Windows, and the next character must be a separator so /home/al doesn't
/// match /home/alex.
pub fn shorten_home(cwd: &str, home: &str, windows: bool) -> String {
    let Some(prefix) = cwd.get(..home.len()).filter(|_| !home.is_empty()) else {
        return cwd.to_string();
    };
    let same = if windows {
        prefix.to_lowercase() == home.to_lowercase()
    } else {
        prefix == home
    };
    let rest = &cwd[home.len()..];
    if same && (rest.is_empty() || rest.starts_with(['\\', '/'])) {
        format!("~{rest}")
    } else {
        cwd.to_string()
    }
}

/// Time from `now` until `reset` (both Unix seconds) in its two largest units,
/// rounded up to the smaller one: `3d4h`, `2h14m`, `9m`. None once `reset` has
/// passed.
pub fn countdown(reset: f64, now: i64) -> Option<String> {
    let secs = reset - now as f64;
    if secs <= 0.0 {
        return None;
    }
    let mins = (secs / 60.0).ceil() as i64;
    Some(if mins < 60 {
        format!("{mins}m")
    } else if mins < 1440 {
        format!("{}h{}m", mins / 60, mins % 60)
    } else {
        // Whole days drop the minutes, so round up to the hour instead
        let hours = (mins + 59) / 60;
        format!("{}d{}h", hours / 24, hours % 24)
    })
}

/// What `render` needs besides the session JSON, gathered by main.
pub struct Env<'a> {
    /// Shortened to `~` at the start of the directory
    pub home: &'a str,
    /// Paths compare case-insensitively, as on Windows
    pub windows: bool,
    /// As `git::parse_status` formats it, or empty outside a repo
    pub branch: &'a str,
    /// The subscription plan, from Claude Code's config
    pub plan: Option<&'a str>,
    /// Current Unix time in seconds, for the rate-limit countdowns
    pub now: i64,
    pub hidden: Hidden,
}

/// Segments in `env.hidden` are left out, and the second line too when both
/// `dir` and `git` are hidden, so its height doesn't depend on being in a repo.
pub fn render(input: &Value, env: &Env) -> String {
    let Env {
        home,
        windows,
        branch,
        plan,
        now,
        hidden,
    } = *env;
    let mut parts = Vec::new();

    // Model, with its context window size, the effort level and fast mode in
    // parentheses. The size sits here rather than by the usage bar because the
    // bar's percentage is of the auto-compact window, which can be smaller.
    if let Some(mut model) = text(input, "/model/display_name") {
        let mut details = Vec::new();
        if let Some(size) = number(input, "/context_window/context_window_size").and_then(tokens) {
            // Some names already end in the size: "Sonnet 4.6 (1M context)".
            // Hiding the size takes it out of those too
            model = model
                .strip_suffix(&format!(" ({size} context)"))
                .unwrap_or(model);
            if !hidden.size {
                details.push(size);
            }
        }
        if !hidden.effort
            && let Some(level) = text(input, "/effort/level")
        {
            details.push(level.to_string());
        }
        if !hidden.fast && flag(input, "/fast_mode") {
            details.push("fast".to_string());
        }
        let label = if details.is_empty() {
            model.to_string()
        } else {
            format!("{model} ({})", details.join(", "))
        };
        parts.push(paint(33, &label));
    }

    // Output style (only shown when not the default)
    if !hidden.style
        && let Some(style) = text(input, "/output_style/name").filter(|s| *s != "default")
    {
        parts.push(paint(37, style));
    }

    // Context usage, drawn as a bar with the consumed share filled in. It counts
    // against the auto-compact window (the model's full one before 2.1.336).
    if !hidden.context
        && let Some(used) = number(input, "/context_window/used_percentage")
    {
        const WIDTH: i64 = 10;
        let pct = used.round() as i64;
        let filled = pct
            .saturating_mul(WIDTH)
            .saturating_add(50)
            .div_euclid(100)
            .clamp(0, WIDTH);

        // Green while there is room, amber above 40%, red above 90%
        let color = if pct > 90 {
            31
        } else if pct > 40 {
            33
        } else {
            32
        };

        let on = "\u{2588}".repeat(filled as usize);
        let off = "\u{2591}".repeat((WIDTH - filled) as usize);
        parts.push(format!(
            "{}\x1b[90m{off}\x1b[0m {}",
            paint(color, &on),
            paint(color, &format!("{pct}%"))
        ));

        // What the percentage is of, unless that's the size by the model
        if !hidden.window
            && let Some(size) = number(input, "/context_window/context_window_size")
            && let Some(window) = compact_window(context_tokens(input), pct, size).and_then(tokens)
        {
            parts.push(paint(90, &format!("of {window}")));
        }
    }

    // Session cost, when Claude Code reports one
    if !hidden.cost
        && let Some(cost) = number(input, "/cost/total_cost_usd")
    {
        parts.push(paint(32, &format!("${}", money(cost))));
    }

    // Subscription plan, ahead of the limits it sets
    if !hidden.plan
        && let Some(plan) = plan
    {
        parts.push(paint(36, plan));
    }

    // Claude.ai subscription rate limits (5h / 7d), white until they pass 90%,
    // each followed by the time left until its window resets
    for (name, window) in [
        ("5h", "/rate_limits/five_hour"),
        ("7d", "/rate_limits/seven_day"),
    ] {
        if !hidden.limits
            && let Some(used) = number(input, &format!("{window}/used_percentage"))
        {
            let n = used.round() as i64;
            parts.push(paint(if n > 90 { 31 } else { 37 }, &format!("{name}:{n}%")));
            if !hidden.resets
                && let Some(left) = number(input, &format!("{window}/resets_at"))
                    .and_then(|reset| countdown(reset, now))
            {
                parts.push(paint(90, &format!("\u{21bb}{left}")));
            }
        }
    }

    // Second line: directory and git branch
    if hidden.dir && hidden.git {
        return parts.join(" ");
    }
    let mut repo = Vec::new();
    if !hidden.dir {
        repo.push(paint(34, &shorten_home(cwd(input), home, windows)));
    }
    if !hidden.git && !branch.is_empty() {
        repo.push(paint(32, &format!("({branch})")));
    }

    format!("{}\n{}", parts.join(" "), repo.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: &str = r"C:\Users\alex";
    const NOW: i64 = 1_738_400_000;

    /// The environment most tests render in: Windows paths, no branch or plan.
    fn env() -> Env<'static> {
        Env {
            home: HOME,
            windows: true,
            branch: "",
            plan: None,
            now: NOW,
            hidden: Hidden::default(),
        }
    }

    fn input(json: &str) -> Value {
        parse_input(json.as_bytes())
    }

    /// The output with ANSI color codes removed.
    fn plain(s: &str) -> String {
        let mut out = String::new();
        let mut chars = s.chars();
        while let Some(c) = chars.next() {
            if c == '\x1b' {
                chars.by_ref().find(|&c| c == 'm');
            } else {
                out.push(c);
            }
        }
        out
    }

    fn first_line(json: &str) -> String {
        let out = render(&input(json), &env());
        plain(out.split('\n').next().unwrap())
    }

    fn bar(pct: f64) -> String {
        first_line(&format!(
            r#"{{"context_window":{{"used_percentage":{pct}}}}}"#
        ))
    }

    #[test]
    fn full_input_matches_exact_output() {
        let json = r#"{
            "model": {"display_name": "Opus 5.5"},
            "effort": {"level": "high"},
            "fast_mode": false,
            "workspace": {"current_dir": "C:\\Users\\alex\\src\\app"},
            "context_window": {
                "used_percentage": 45.5,
                "current_usage": {
                    "input_tokens": 1000,
                    "output_tokens": 500,
                    "cache_creation_input_tokens": 3000,
                    "cache_read_input_tokens": 180000
                },
                "context_window_size": 1000000
            },
            "cost": {"total_cost_usd": 1.235},
            "rate_limits": {
                "five_hour": {"used_percentage": 92.4, "resets_at": 1738408040},
                "seven_day": {"used_percentage": 30, "resets_at": 1738673600}
            }
        }"#;
        let expected = concat!(
            "\x1b[33mOpus 5.5 (1M, high)\x1b[0m ",
            "\x1b[33m\u{2588}\u{2588}\u{2588}\u{2588}\u{2588}\x1b[0m",
            "\x1b[90m\u{2591}\u{2591}\u{2591}\u{2591}\u{2591}\x1b[0m \x1b[33m46%\x1b[0m \x1b[90mof 400k\x1b[0m ",
            "\x1b[32m$1.24\x1b[0m \x1b[36mMax 5x\x1b[0m \x1b[31m5h:92%\x1b[0m \x1b[90m\u{21bb}2h14m\x1b[0m ",
            "\x1b[37m7d:30%\x1b[0m \x1b[90m\u{21bb}3d4h\x1b[0m\n",
            "\x1b[34m~\\src\\app\x1b[0m \x1b[32m(master*+ \u{2191}2)\x1b[0m",
        );
        assert_eq!(
            render(
                &input(json),
                &Env {
                    branch: "master*+ \u{2191}2",
                    plan: Some("Max 5x"),
                    ..env()
                }
            ),
            expected
        );
    }

    #[test]
    fn hidden_segments_are_left_out() {
        let json = r#"{
            "model": {"display_name": "Opus"},
            "effort": {"level": "high"},
            "fast_mode": true,
            "output_style": {"name": "Explanatory"},
            "workspace": {"current_dir": "/w"},
            "context_window": {
                "used_percentage": 50,
                "current_usage": {"input_tokens": 50000},
                "context_window_size": 200000
            },
            "cost": {"total_cost_usd": 1},
            "rate_limits": {"five_hour": {"used_percentage": 10, "resets_at": 1738400600}}
        }"#;
        let show = |hidden: Hidden, branch: &str| {
            plain(&render(
                &input(json),
                &Env {
                    windows: false,
                    branch,
                    plan: Some("Pro"),
                    hidden,
                    ..env()
                },
            ))
        };
        let bar = "\u{2588}".repeat(5) + &"\u{2591}".repeat(5) + " 50% of 100k";

        assert_eq!(
            show(Hidden::default(), "main"),
            format!(
                "Opus (200k, high, fast) Explanatory {bar} $1.00 Pro 5h:10% \u{21bb}10m\n/w (main)"
            )
        );
        let none = Hidden {
            size: true,
            effort: true,
            fast: true,
            style: true,
            context: true,
            cost: true,
            plan: true,
            resets: true,
            ..Hidden::default()
        };
        assert_eq!(show(none, "main"), "Opus 5h:10%\n/w (main)");
        let window = Hidden {
            window: true,
            ..Hidden::default()
        };
        assert!(show(window, "main").contains(" 50% $1.00 "));
        let first = Hidden {
            effort: true,
            limits: true,
            dir: true,
            ..Hidden::default()
        };
        assert_eq!(
            show(first, "main"),
            format!("Opus (200k, fast) Explanatory {bar} $1.00 Pro\n(main)")
        );
        // Hiding only dir keeps the second line, even outside a repo
        let dir = || Hidden {
            dir: true,
            ..Hidden::default()
        };
        assert!(show(dir(), "").ends_with('\n'));
        let no_repo = Hidden {
            dir: true,
            git: true,
            ..Hidden::default()
        };
        assert!(!show(no_repo, "main").contains('\n'));
    }

    #[test]
    fn bar_fills_by_rounded_percentage() {
        assert_eq!(bar(0.0), "\u{2591}".repeat(10) + " 0%");
        assert_eq!(bar(4.4), "\u{2591}".repeat(10) + " 4%");
        assert_eq!(
            bar(4.9),
            "\u{2588}".to_string() + &"\u{2591}".repeat(9) + " 5%"
        );
        assert_eq!(
            bar(45.5),
            "\u{2588}".repeat(5) + &"\u{2591}".repeat(5) + " 46%"
        );
        assert_eq!(bar(95.0), "\u{2588}".repeat(10) + " 95%");
        assert_eq!(bar(150.0), "\u{2588}".repeat(10) + " 150%");
    }

    #[test]
    fn bar_color_follows_thresholds() {
        let color = |pct: f64| {
            let json = format!(r#"{{"context_window":{{"used_percentage":{pct}}}}}"#);
            render(&input(&json), &env())[..5].to_string()
        };
        assert_eq!(color(40.0), "\x1b[32m");
        assert_eq!(color(41.0), "\x1b[33m");
        assert_eq!(color(90.0), "\x1b[33m");
        assert_eq!(color(91.0), "\x1b[31m");
    }

    #[test]
    fn invalid_or_empty_input_renders_empty_lines() {
        for raw in ["", "null", "42", "not json", "[1,2]"] {
            assert_eq!(
                render(&input(raw), &env()),
                "\n\x1b[34m\x1b[0m",
                "input {raw:?}"
            );
        }
    }

    #[test]
    fn non_numeric_values_are_skipped() {
        let json = r#"{
            "context_window": {"used_percentage": "x"},
            "cost": {"total_cost_usd": null},
            "rate_limits": {"five_hour": {"used_percentage": "oops"}, "seven_day": {"used_percentage": 12}}
        }"#;
        assert_eq!(first_line(json), "7d:12%");
    }

    #[test]
    fn missing_effort_shows_model_only() {
        assert_eq!(
            first_line(r#"{"model":{"display_name":"Sonnet 5.5"}}"#),
            "Sonnet 5.5"
        );
    }

    #[test]
    fn fast_mode_follows_effort_in_parentheses() {
        let model = r#""model":{"display_name":"Opus"}"#;
        assert_eq!(
            first_line(&format!(
                r#"{{{model},"effort":{{"level":"high"}},"fast_mode":true}}"#
            )),
            "Opus (high, fast)"
        );
        assert_eq!(
            first_line(&format!(r#"{{{model},"fast_mode":true}}"#)),
            "Opus (fast)"
        );
        assert_eq!(
            first_line(&format!(
                r#"{{{model},"effort":{{"level":"high"}},"fast_mode":false}}"#
            )),
            "Opus (high)"
        );
        assert_eq!(
            first_line(&format!(r#"{{{model},"fast_mode":"yes"}}"#)),
            "Opus"
        );
        assert_eq!(first_line(r#"{"fast_mode":true}"#), "");
    }

    #[test]
    fn context_size_leads_the_parentheses() {
        let model = |name: &str, size: &str| {
            first_line(&format!(
                r#"{{"model":{{"display_name":"{name}"}},"context_window":{{"context_window_size":{size}}}}}"#
            ))
        };
        assert_eq!(model("Opus 5.6", "1000000"), "Opus 5.6 (1M)");
        assert_eq!(model("Sonnet 4.6", "200000"), "Sonnet 4.6 (200k)");
        for size in ["null", "0", "-5", r#""1M""#] {
            assert_eq!(model("Opus 5.6", size), "Opus 5.6", "size {size}");
        }
        // Claude Code puts the size in some names itself; it's shown once
        assert_eq!(
            model("Sonnet 4.6 (1M context)", "1000000"),
            "Sonnet 4.6 (1M)"
        );
        assert_eq!(
            model("Sonnet 4.6 (1M context)", "null"),
            "Sonnet 4.6 (1M context)"
        );
        // Hiding the size takes it out of the name as well
        let named = r#"{
            "model": {"display_name": "Sonnet 4.6 (1M context)"},
            "effort": {"level": "high"},
            "context_window": {"context_window_size": 1000000}
        }"#;
        let hidden = Hidden {
            size: true,
            ..Hidden::default()
        };
        let out = plain(&render(&input(named), &Env { hidden, ..env() }));
        assert_eq!(out.lines().next(), Some("Sonnet 4.6 (high)"));
        // Nothing to attach it to without a model
        assert_eq!(
            first_line(r#"{"context_window":{"context_window_size":200000}}"#),
            ""
        );
    }

    #[test]
    fn compact_window_is_recovered_from_the_rounded_percentage() {
        let window = |used: f64, pct: i64| compact_window(used, pct, 1_000_000.0);
        // Sent by Claude Code 2.1.357 for --autocompact 400k and 150k
        assert_eq!(window(38_540.0, 10), Some(400_000.0));
        assert_eq!(window(38_200.0, 25), Some(150_000.0));
        // No round number fits: the plain estimate
        assert_eq!(window(330_300.0, 90), Some(367_000.0));

        // The full window, or too early to rule it out
        assert_eq!(window(460_000.0, 46), None);
        assert_eq!(window(38_540.0, 4), None);
        // 600k and 700k both fit
        assert_eq!(window(38_540.0, 6), None);
        assert_eq!(window(38_540.0, 0), None);
        assert_eq!(window(0.0, 10), None);
        assert_eq!(window(450_000.0, 100), None);
    }

    #[test]
    fn compact_window_ignores_the_session_token_total() {
        // Before 2.1.132 total_input_tokens could be below the current context
        let line = |usage: &str| {
            first_line(&format!(
                r#"{{"context_window":{{"used_percentage":40,"total_input_tokens":5000,
                "context_window_size":200000,"current_usage":{usage}}}}}"#
            ))
        };
        let bar = "\u{2588}".repeat(4) + &"\u{2591}".repeat(6) + " 40%";
        let full = r#"{"input_tokens":2000,"cache_read_input_tokens":78000}"#;
        assert_eq!(line(full), bar);
        assert_eq!(line("null"), bar);
        let compact = r#"{"input_tokens":2000,"cache_read_input_tokens":38000}"#;
        assert_eq!(line(compact), format!("{bar} of 100k"));
    }

    #[test]
    fn compact_windows_in_100k_steps_are_never_wrong() {
        for expected in (1..=10).map(|n| f64::from(n) * 100_000.0) {
            for used in (1_000..expected as i64).step_by(1_000) {
                let pct = (used as f64 * 100.0 / expected).round() as i64;
                if let Some(window) = compact_window(used as f64, pct, 1_000_000.0) {
                    assert_eq!(window, expected, "{used} tokens at {pct}%");
                }
            }
        }
    }

    #[test]
    fn token_counts_are_shortened() {
        let short = |count: f64| tokens(count).unwrap_or_default();
        assert_eq!(short(400.0), "");
        assert_eq!(short(128_000.0), "128k");
        assert_eq!(short(262_144.0), "262k");
        assert_eq!(short(999_999.0), "1M");
        assert_eq!(short(1_048_576.0), "1M");
        assert_eq!(short(1_500_000.0), "1.5M");
        assert_eq!(short(10_000_000.0), "10M");
    }

    #[test]
    fn output_style_shown_only_when_not_default() {
        assert_eq!(first_line(r#"{"output_style":{"name":"default"}}"#), "");
        assert_eq!(
            first_line(r#"{"output_style":{"name":"Explanatory"}}"#),
            "Explanatory"
        );
    }

    #[test]
    fn cwd_falls_back_to_top_level_field() {
        let out = render(&input(r#"{"cwd":"D:\\work"}"#), &env());
        assert_eq!(plain(&out), "\nD:\\work");
    }

    #[test]
    fn home_is_case_insensitive_on_windows_only() {
        assert_eq!(shorten_home(r"c:\users\ALEX\x", HOME, true), r"~\x");
        assert_eq!(
            shorten_home("/Home/alex/x", "/home/alex", false),
            "/Home/alex/x"
        );
        assert_eq!(shorten_home("/home/alex/x", "/home/alex", false), "~/x");
    }

    #[test]
    fn home_must_end_at_a_separator() {
        assert_eq!(
            shorten_home(r"C:\Users\alex2\x", HOME, true),
            r"C:\Users\alex2\x"
        );
        assert_eq!(
            shorten_home("/home/alexander", "/home/alex", false),
            "/home/alexander"
        );
    }

    #[test]
    fn home_itself_becomes_tilde() {
        assert_eq!(shorten_home(HOME, HOME, true), "~");
    }

    #[test]
    fn empty_home_or_cwd_is_left_alone() {
        assert_eq!(shorten_home("/srv/app", "", false), "/srv/app");
        assert_eq!(shorten_home("", HOME, true), "");
    }

    #[test]
    fn money_rounds_decimal_ties_away_from_zero() {
        // Each of these is stored just below the tie, so {:.2} rounds it down
        assert_eq!(money(0.145), "0.15");
        assert_eq!(money(1.005), "1.01");
        assert_eq!(money(2.675), "2.68");
        // Exact binary ties, which {:.2} rounds to even
        assert_eq!(money(0.125), "0.13");
        assert_eq!(money(0.375), "0.38");
        assert_eq!(money(1.235), "1.24");
    }

    #[test]
    fn money_rounds_non_ties_to_nearest_cent() {
        assert_eq!(money(0.994), "0.99");
        assert_eq!(money(0.1449), "0.14");
        assert_eq!(money(0.0000001), "0.00");
    }

    #[test]
    fn money_carries_round_up_into_whole_dollars() {
        assert_eq!(money(9.995), "10.00");
        assert_eq!(money(99.999), "100.00");
        assert_eq!(money(0.996), "1.00");
    }

    #[test]
    fn money_pads_to_two_decimals() {
        assert_eq!(money(0.0), "0.00");
        assert_eq!(money(5.0), "5.00");
        assert_eq!(money(0.1), "0.10");
        assert_eq!(money(12345.6), "12345.60");
    }

    #[test]
    fn money_signs_only_non_zero_negatives() {
        assert_eq!(money(-0.0), "0.00");
        assert_eq!(money(-0.001), "0.00");
        assert_eq!(money(-0.145), "-0.15");
    }

    #[test]
    fn cost_is_shown_with_decimal_rounding() {
        assert_eq!(first_line(r#"{"cost":{"total_cost_usd":0.145}}"#), "$0.15");
    }

    #[test]
    fn countdown_rounds_up_to_the_minute_in_two_units() {
        let at = |secs: i64| countdown((NOW + secs) as f64, NOW);
        assert_eq!(at(1).as_deref(), Some("1m"));
        assert_eq!(at(60).as_deref(), Some("1m"));
        assert_eq!(at(61).as_deref(), Some("2m"));
        assert_eq!(at(3_599).as_deref(), Some("1h0m"));
        assert_eq!(at(8_040).as_deref(), Some("2h14m"));
        assert_eq!(at(86_340).as_deref(), Some("23h59m"));
        assert_eq!(at(86_400).as_deref(), Some("1d0h"));
        assert_eq!(at(86_401).as_deref(), Some("1d1h"));
        assert_eq!(at(273_600).as_deref(), Some("3d4h"));
        assert_eq!(at(273_600 + 1_800).as_deref(), Some("3d5h"));
        assert_eq!(at(0), None);
        assert_eq!(at(-30), None);
    }

    #[test]
    fn reset_countdown_needs_a_future_reset_time() {
        let limits = |reset: &str| {
            first_line(&format!(
                r#"{{"rate_limits":{{"five_hour":{{"used_percentage":10,"resets_at":{reset}}}}}}}"#
            ))
        };
        assert_eq!(limits(&(NOW + 600).to_string()), "5h:10% \u{21bb}10m");
        assert_eq!(limits(&(NOW - 600).to_string()), "5h:10%");
        assert_eq!(limits(r#""soon""#), "5h:10%");
        assert_eq!(limits("null"), "5h:10%");
    }

    #[test]
    fn control_characters_are_dropped_from_text_fields() {
        let json = r#"{
            "model": {"display_name": "Opus\u001b[2J"},
            "effort": {"level": "hi\u0007gh"},
            "output_style": {"name": "Ex\u009bplain"},
            "workspace": {"current_dir": "/w/x\u001b]8;;http://e\u0007y"}
        }"#;
        let expected = concat!(
            "\x1b[33mOpus[2J (high)\x1b[0m \x1b[37mExplain\x1b[0m\n",
            "\x1b[34m/w/x]8;;http://ey\x1b[0m \x1b[32m(main)\x1b[0m",
        );
        assert_eq!(
            render(
                &input(json),
                &Env {
                    windows: false,
                    branch: "ma\nin",
                    ..env()
                }
            ),
            expected
        );
    }
}
