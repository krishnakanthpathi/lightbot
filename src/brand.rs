//! LightBot EVE-inspired white-and-cyan mascot banner for CLI showcase and version output.

use std::io::IsTerminal;

/// Render the sleek white floating pod mascot with cyan eyes.
pub fn render_banner(use_color: bool, extra_line: Option<&str>) -> String {
    let version = env!("CARGO_PKG_VERSION");
    let info_line = extra_line.unwrap_or("MCP Gateways · Skills · LightMem");

    if !use_color {
        return format!(
            "       .---------.\n\
             \x20    .'  _________  '.    LightBot v{version}\n\
             \x20   /   |  ≡   ≡  |   \\   Minimal Rust AI Agent\n\
             \x20  |    |_________|    |  {info_line}\n\
             \x20   \\                 /\n\
             \x20  ( |   .-------.   | )\n\
             \x20   \\|   |       |   |/\n\
             \x20    '._  \\     /  _.'\n\
             \x20          '---'"
        );
    }

    let w = "\x1b[97m"; // glossy pearl white
    let d = "\x1b[90m"; // dark visor frame
    let c = "\x1b[96m"; // glowing cyan scanline eyes & accent
    let b = "\x1b[1;97m";
    let r = "\x1b[0m";

    format!(
        "{w}       .---------.{r}\n\
         {w}     .'  {d}_________{w}  '.    {b}LightBot{r} {c}v{version}{r}\n\
         {w}    /   {d}|{c}  ≡   ≡  {d}|{w}   \\   Minimal Rust AI Agent\n\
         {w}   |    {d}|_________|{w}    |  {d}{info_line}{r}\n\
         {w}    \\                 /{r}\n\
         {w}   ( |   .-------.   | ){r}\n\
         {w}    \\|   |       |   |/{r}\n\
         {w}     '._  \\     /  _.'{r}\n\
         {w}           '---'{r}"
    )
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
        let plain = render_banner(false, None);
        assert!(plain.contains("LightBot v"));
        assert!(!plain.contains("\x1b["));

        let color = render_banner(true, Some("Test line"));
        assert!(color.contains("Test line"));
        assert!(color.contains("\x1b[96m"));
    }
}
