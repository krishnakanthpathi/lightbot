//! LightBot EVE-inspired mascot banner for CLI showcase and version output.

use std::io::IsTerminal;

pub const EVE_SPRITE: &[&str] = &[
    ".........WWWWWWWW.........",
    ".......WWWWWWWWWWWW.......",
    ".....WWWWWVVVVVVWWWWW.....",
    "....WWWVVVVVVVVVVVVWWW....",
    "...WWVVVEEEEVVEEEEVVVWW...",
    "...WWVVVDDDDVVDDDDVVVWW...",
    "....WWWVVVVVVVVVVVVWWW....",
    "......WWWWWWWWWWWWWW......",
    "..........................",
    "...WWWWWWWWWWWWWWWWSSSS...",
    "..WWWWWWWWWWWWWWWWWWSSSS..",
    ".WWWW.WWWWWWWWWWWWWW.SSSS.",
    ".SWW..WWWWWWWWWWWWWW..SSS.",
    ".SWW..WWWWWWWWWWWWWW..SSS.",
    ".SS....WWWWWWWWWWWW....SS.",
    "..S.....WWWWWWWWWW.....S..",
    ".........WWWWWWWW.........",
    "..........WWWWWW..........",
];

pub fn palette_rgb(ch: char) -> Option<(u8, u8, u8)> {
    match ch {
        'W' => Some((255, 255, 255)), // glossy white
        'S' => Some((225, 229, 236)), // soft white shading
        'V' => Some((13, 13, 15)),    // pitch-black visor
        'E' => Some((36, 178, 250)),  // bright cyan scanline
        'D' => Some((14, 96, 158)),   // deep blue scanline
        _ => None,
    }
}

/// Render the sleek white EVE mascot diagram next to LightBot metadata.
pub fn render_banner(use_color: bool, info_lines: &[String]) -> String {
    let version = env!("CARGO_PKG_VERSION");

    if !use_color {
        let art = [
            "        .---------.       ",
            "      .'  _______  '.     ",
            "     /   / == == \\   \\    ",
            "    |   |_________|   |   ",
            "     \\               /    ",
            "    (  .-----------.  )   ",
            "    | |             | |   ",
            "     \\ \\           / /    ",
            "      '._'-------'_.'     ",
        ];
        return join_art_and_info(&art, version, info_lines, false);
    }

    let mut rows = Vec::with_capacity(EVE_SPRITE.len() / 2);
    for pair in EVE_SPRITE.chunks_exact(2) {
        let top = pair[0];
        let bot = pair[1];
        let mut line = String::new();
        for (tc, bc) in top.chars().zip(bot.chars()) {
            match (palette_rgb(tc), palette_rgb(bc)) {
                (None, None) => line.push(' '),
                (Some((r, g, b)), Some((r2, g2, b2))) if (r, g, b) == (r2, g2, b2) => {
                    line.push_str(&format!("\x1b[38;2;{r};{g};{b}m█\x1b[0m"));
                }
                (Some((r, g, b)), Some((r2, g2, b2))) => {
                    line.push_str(&format!(
                        "\x1b[38;2;{r};{g};{b}m\x1b[48;2;{r2};{g2};{b2}m▀\x1b[0m"
                    ));
                }
                (Some((r, g, b)), None) => {
                    line.push_str(&format!("\x1b[38;2;{r};{g};{b}m▀\x1b[0m"));
                }
                (None, Some((r2, g2, b2))) => {
                    line.push_str(&format!("\x1b[38;2;{r2};{g2};{b2}m▄\x1b[0m"));
                }
            }
        }
        rows.push(line);
    }
    let refs: Vec<&str> = rows.iter().map(|s| s.as_str()).collect();
    join_art_and_info(&refs, version, info_lines, true)
}

fn join_art_and_info(art: &[&str], version: &str, info_lines: &[String], use_color: bool) -> String {
    let mut right: Vec<String> = Vec::new();
    if use_color {
        right.push(format!("\x1b[1;97mLightBot\x1b[0m \x1b[96mv{version}\x1b[0m"));
        right.push("\x1b[90mMinimal · Small · Accurate Rust AI Agent\x1b[0m".to_string());
    } else {
        right.push(format!("LightBot v{version}"));
        right.push("Minimal · Small · Accurate Rust AI Agent".to_string());
    }
    for line in info_lines {
        if use_color {
            right.push(format!("\x1b[37m{line}\x1b[0m"));
        } else {
            right.push(line.clone());
        }
    }

    let mut out = Vec::with_capacity(art.len());
    for (idx, sprite_row) in art.iter().enumerate() {
        let info = if idx >= 2 {
            right.get(idx - 2).map(|s| s.as_str()).unwrap_or("")
        } else {
            ""
        };
        if info.is_empty() {
            out.push(format!("  {sprite_row}"));
        } else {
            out.push(format!("  {sprite_row}   {info}"));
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
    fn renders_plain_and_ansi_banners_with_version() {
        let plain = render_banner(false, &["model: test".to_string()]);
        assert!(plain.contains("LightBot v"));
        assert!(plain.contains("model: test"));
        assert!(!plain.contains("\x1b["));

        let color = render_banner(true, &["endpoint: http://127.0.0.1:11434/v1".to_string()]);
        assert!(color.contains("endpoint: http://127.0.0.1:11434/v1"));
        assert!(color.contains("\x1b[38;2;36;178;250m"));
    }
}
