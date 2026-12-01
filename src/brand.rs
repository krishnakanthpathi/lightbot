//! LightBot EVE-inspired Black & White Monokai mascot banner for CLI and TUI.

use std::io::IsTerminal;

/// Crisp Braille silhouette generated from assets/lightbot-mascot.png.
pub const EVE_BRAILLE: &[&str] = &[
    "⠀⠀⠀⠀⠀⠀⢀⣠⣤⣤⣤⣤⣤⣄⡀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀",
    "⠀⠀⠀⠀⢀⣴⡿⠟⠛⠉⠉⠉⠙⠛⢿⣷⣄⠀⠀⠀⠀⠀⠀⠀⠀⠀",
    "⠀⠀⠀⠀⣿⡏⠀⠰⣶⣦⠀⠀⣤⣤⡄⠙⣿⡆⠀⠀⠀⠀⠀⠀⠀⠀",
    "⠀⠀⠀⠀⠻⢷⣤⣀⣀⡀⠀⠀⠀⠀⣀⣠⡿⠁⠀⠀⠀⠀⠀⠀⠀⠀",
    "⠀⠀⠀⠀⠀⢀⣈⣉⣹⣿⣿⣿⣭⣿⣭⣷⣦⡀⠀⠀⠀⠀⠀⠀⠀⠀",
    "⠀⠀⠀⠀⣻⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣇⣦⡀⠀⠀⠀⠀⠀⠀",
    "⠀⠀⢠⣾⣿⡟⣾⣿⣻⣿⣿⣿⣿⣿⣿⣿⣿⡇⠉⠻⣦⣄⠀⠀⠀⠀",
    "⠀⢠⣿⣿⣿⠹⣿⣿⣯⢿⣿⣿⣿⣿⣿⣿⣿⡇⠀⠀⠈⠙⢧⡀⠀⠀",
    "⠀⣼⣿⣿⠇⠀⠘⢿⣿⣏⣿⣿⣿⣿⣿⣿⡿⠁⠀⠀⠀⠀⠀⠙⠆⠀",
    "⠀⢿⣿⡟⠀⠀⠀⠀⠙⣿⣿⣿⣿⣿⣿⡿⠁⠀⠀⠀⠀⠀⠀⠀⠀⠀",
    "⠀⠘⠛⠀⠀⠀⠀⠀⠀⠀⠙⠛⠿⠛⠋⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀",
];

/// Render the Black & White Monokai EVE mascot diagram next to LightBot metadata.
pub fn render_banner(use_color: bool, info_lines: &[String]) -> String {
    let version = env!("CARGO_PKG_VERSION");

    let mut right: Vec<String> = Vec::new();
    if use_color {
        right.push(format!(
            "\x1b[1;38;2;248;248;242mLightBot\x1b[0m \x1b[38;2;102;217;239mv{version}\x1b[0m"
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

    let mut out = Vec::with_capacity(EVE_BRAILLE.len());
    for (idx, sprite_row) in EVE_BRAILLE.iter().enumerate() {
        let rendered_sprite = if use_color {
            format!("\x1b[38;2;248;248;242m{sprite_row}\x1b[0m")
        } else {
            (*sprite_row).to_string()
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
    fn renders_plain_and_monokai_banners_with_version() {
        let plain = render_banner(false, &["model: test".to_string()]);
        assert!(plain.contains("LightBot v"));
        assert!(plain.contains("model: test"));
        assert!(!plain.contains("\x1b["));

        let color = render_banner(true, &["endpoint: http://127.0.0.1:11434/v1".to_string()]);
        assert!(color.contains("endpoint: http://127.0.0.1:11434/v1"));
        assert!(color.contains("\x1b[38;2;248;248;242m"));
    }
}
