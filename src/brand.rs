//! LightBot EVE-inspired Black & White Monokai mascot with blue eyes.

use std::io::IsTerminal;

/// One row of the Braille mascot: `(left_white, blue_eyes, right_white)`.
pub struct MascotRow {
    pub left: &'static str,
    pub eyes: &'static str,
    pub right: &'static str,
}

/// Crisp Braille silhouette generated from assets/lightbot-mascot.png.
pub const MASCOT_ROWS: &[MascotRow] = &[
    MascotRow { left: "⠀⠀⠀⠀⠀⠀⠀⢀⣀⣤⣤⣤⣤⣀⡀⠀⠀⠀⠀⠀⠀⠀", eyes: "", right: "" },
    MascotRow { left: "⠀⠀⠀⠀⠀⣠⣶⡿⠿⠛⠛⠛⠛⠿⢿⣷⣄⠀⠀⠀⠀⠀", eyes: "", right: "" },
    MascotRow { left: "⠀⠀⠀⠀⢰⡿⠁", eyes: "⣴⣶⣦⡄⢀⣴⣶⣦", right: "⠈⢻⡆⠀⠀⠀⠀" },
    MascotRow { left: "⠀⠀⠀⠀⠘⢿⣤", eyes: "⠈⠉⠉⠁⠈⠉⠉⠁", right: "⣤⡾⠃⠀⠀⠀⠀" },
    MascotRow { left: "⠀⠀⠀⠀⢠⣤⣤⣭⣭⣽⣿⣿⣯⣭⣭⣤⣤⡄⠀⠀⠀⠀", eyes: "", right: "" },
    MascotRow { left: "⠀⠀⠀⣴⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣧⠀⠀⠀", eyes: "", right: "" },
    MascotRow { left: "⠀⠀⣸⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣇⠀⠀", eyes: "", right: "" },
    MascotRow { left: "⠀⠀⣿⣿⡿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⢿⣿⣿⡀⠀", eyes: "", right: "" },
    MascotRow { left: "⠀⢸⣿⡿⠁⠹⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⠏⠈⢿⣿⡇⠀", eyes: "", right: "" },
    MascotRow { left: "⠀⠸⠟⠁⠀⠀⠘⢿⣿⣿⣿⣿⣿⣿⡿⠋⠀⠀⠈⠻⠇⠀", eyes: "", right: "" },
    MascotRow { left: "⠀⠀⠀⠀⠀⠀⠀⠀⠈⠙⠛⠛⠋⠁⠀⠀⠀⠀⠀⠀⠀⠀", eyes: "", right: "" },
];

/// Render the Black & White Monokai EVE mascot (with blue eyes) next to LightBot metadata.
pub fn render_banner(use_color: bool, info_lines: &[String]) -> String {
    let version = env!("CARGO_PKG_VERSION");

    let mut right: Vec<String> = Vec::new();
    if use_color {
        right.push(format!(
            "\x1b[1;38;2;248;248;242mLightBot\x1b[0m \x1b[38;2;45;168;255mv{version}\x1b[0m"
        ));
        right.push(
            "\x1b[38;2;117;113;94mMinimal · Small · Accurate Rust AI Agent\x1b[0m".to_string(),
        );
    } else {
        right.push(format!("LightBot v{version}"));
        right.push("Minimal · Small · Accurate Rust AI Agent".to_string());
    }
    for line in info_lines {
        if use_color {
            right.push(format!("\x1b[38;2;207;207;194m{line}\x1b[0m"));
        } else {
            right.push(line.clone());
        }
    }

    let mut out = Vec::with_capacity(MASCOT_ROWS.len());
    for (idx, row) in MASCOT_ROWS.iter().enumerate() {
        let rendered_sprite = if use_color {
            if row.eyes.is_empty() {
                format!("\x1b[38;2;248;248;242m{}\x1b[0m", row.left)
            } else {
                format!(
                    "\x1b[38;2;248;248;242m{}\x1b[38;2;45;168;255m{}\x1b[38;2;248;248;242m{}\x1b[0m",
                    row.left, row.eyes, row.right
                )
            }
        } else {
            format!("{}{}{}", row.left, row.eyes, row.right)
        };
        let info = if idx >= 2 {
            right.get(idx - 2).map(|s| s.as_str()).unwrap_or("")
        } else {
            ""
        };
        if info.is_empty() {
            out.push(format!("  {rendered_sprite}"));
        } else {
            out.push(format!("  {rendered_sprite}  {info}"));
        }
    }
    out.join("\n")
}

/// Detect whether stdout supports ANSI colors unless disabled.
pub fn should_use_color(no_color: bool) -> bool {
    !no_color && std::env::var_os("NO_COLOR").is_none() && std::io::stdout().is_terminal()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_plain_and_blue_eye_monokai_banners_with_version() {
        let plain = render_banner(false, &["model: test".to_string()]);
        assert!(plain.contains("LightBot v"));
        assert!(plain.contains("model: test"));
        assert!(!plain.contains("\x1b["));

        let color = render_banner(true, &["endpoint: http://127.0.0.1:11434/v1".to_string()]);
        assert!(color.contains("endpoint: http://127.0.0.1:11434/v1"));
        assert!(color.contains("\x1b[38;2;248;248;242m"));
        assert!(color.contains("\x1b[38;2;45;168;255m"));
    }
}
