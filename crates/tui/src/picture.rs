//! A frame as an SVG picture, for pull requests and the documentation.

use std::fmt::Write;

use crate::{Ground, Rgb, Screen, Theme};

const CELL_WIDTH: f32 = 9.6;
const CELL_HEIGHT: f32 = 22.0;
const PADDING: f32 = 18.0;

pub fn svg(screen: &Screen, theme: &Theme) -> String {
    let ground = theme.ground().unwrap_or(Ground::DARK);
    let width = screen.cols() as f32 * CELL_WIDTH + PADDING * 2.0;
    let height = screen.rows() as f32 * CELL_HEIGHT + PADDING * 2.0;
    let mut out = String::new();
    let mut draw = |text: std::fmt::Arguments<'_>| {
        // Writing to a string can't fail.
        let _ = out.write_fmt(text);
    };
    draw(format_args!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width}\" height=\"{height}\" \
         font-family=\"'JetBrains Mono NL','JetBrains Mono','Geist Mono','SF Mono',Menlo,monospace\" font-size=\"16\">\n\
         <rect width=\"100%\" height=\"100%\" rx=\"10\" fill=\"{}\"/>\n",
        hex(ground.paper)
    ));
    for row in 0..screen.rows() {
        let y = PADDING + row as f32 * CELL_HEIGHT;
        let pieces = screen.pieces(row);
        for (col, width, _, style) in &pieces {
            if let (_, Some(paper)) = theme.colors(*style) {
                let (x, width) = (PADDING + *col as f32 * CELL_WIDTH, *width as f32 * CELL_WIDTH);
                draw(format_args!(
                    "<rect x=\"{x}\" y=\"{y}\" width=\"{width}\" height=\"{CELL_HEIGHT}\" fill=\"{}\"/>\n",
                    hex(paper)
                ));
            }
        }
        for (col, cells, text, style) in &pieces {
            if text.trim().is_empty() {
                continue;
            }
            let x = PADDING + *col as f32 * CELL_WIDTH;
            let (ink, _) = theme.colors(*style);
            // Lines are drawn as shapes: a font leaves gaps between the characters.
            if text.starts_with(['━', '─']) {
                let thick = if text.starts_with('━') { 2.5 } else { 1.0 };
                draw(format_args!(
                    "<rect x=\"{x}\" y=\"{}\" width=\"{}\" height=\"{thick}\" fill=\"{}\"/>\n",
                    y + CELL_HEIGHT / 2.0,
                    *cells as f32 * CELL_WIDTH,
                    hex(ink)
                ));
                continue;
            }
            let weight = if style.bold { " font-weight=\"700\"" } else { "" };
            let slant = if style.italic { " font-style=\"italic\"" } else { "" };
            let line = if style.underline { " text-decoration=\"underline\"" } else { "" };
            draw(format_args!(
                "<text x=\"{x}\" y=\"{}\" fill=\"{}\" xml:space=\"preserve\" textLength=\"{}\"{weight}{slant}{line}>{}</text>\n",
                y + CELL_HEIGHT * 0.72,
                hex(ink),
                *cells as f32 * CELL_WIDTH,
                escape(text)
            ));
        }
    }
    if let Some((col, row)) = screen.cursor {
        draw(format_args!(
            "<rect x=\"{}\" y=\"{}\" width=\"2\" height=\"{}\" fill=\"{}\"/>\n",
            PADDING + col as f32 * CELL_WIDTH,
            PADDING + row as f32 * CELL_HEIGHT + 2.0,
            CELL_HEIGHT - 4.0,
            hex(ground.text)
        ));
    }
    draw(format_args!("</svg>\n"));
    out
}

fn hex(color: Rgb) -> String {
    format!("#{:02x}{:02x}{:02x}", color.0, color.1, color.2)
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}
