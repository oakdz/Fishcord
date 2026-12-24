// SPDX-License-Identifier: GPL-3.0-only
// Fishcord contributors 2026.

//! Other people's text, in whatever direction they write. egui shapes Hebrew and Arabic words
//! correctly but places everything in a line left to right, which scrambles sentences and any
//! numbers or English in them. So lines are broken here first and each one is put in visual order.

use eframe::egui::text::{LayoutJob, TextFormat};
use eframe::egui::{Color32, FontId, Label, Response, RichText, Stroke, Ui};
use unicode_bidi::{BidiClass, BidiInfo, bidi_class};

#[derive(Clone, Copy)]
pub struct Look {
    pub size: f32,
    pub color: Color32,
    pub strike: bool,
}

fn rtl_letter(c: char) -> bool {
    matches!(bidi_class(c), BidiClass::R | BidiClass::AL)
}

fn mirrored(c: char) -> char {
    match c {
        '(' => ')',
        ')' => '(',
        '[' => ']',
        ']' => '[',
        '{' => '}',
        '}' => '{',
        '<' => '>',
        '>' => '<',
        '«' => '»',
        '»' => '«',
        _ => c,
    }
}

/// Pieces of a right-to-left run, left to right. Each word stays whole, since shaping turns it
/// around; what is between words has no direction of its own and is turned around here.
fn rtl_pieces(run: &str) -> Vec<String> {
    let mut pieces: Vec<(bool, String)> = Vec::new();
    for c in run.chars() {
        let mark = bidi_class(c) == BidiClass::NSM;
        match pieces.last_mut() {
            Some((true, word)) if rtl_letter(c) || mark => word.push(c),
            _ => pieces.push((rtl_letter(c), mirrored(c).to_string())),
        }
    }
    pieces.into_iter().rev().map(|(_, p)| p).collect()
}

/// Break one paragraph into lines no wider than `width`, at spaces.
fn break_lines(
    text: &str,
    width: f32,
    measure: &mut impl FnMut(&str) -> f32,
) -> Vec<(usize, usize)> {
    let mut lines = Vec::new();
    let (mut start, mut at, mut used) = (0, 0, 0.0);
    for word in text.split_inclusive(char::is_whitespace) {
        let w = measure(word);
        if used > 0.0 && used + measure(word.trim_end()) > width {
            lines.push((start, at));
            start = at;
            used = 0.0;
        }
        used += w;
        at += word.len();
    }
    lines.push((start, text.len()));
    lines
}

/// The pieces of every line, in the order they appear from left to right.
fn visual_lines(text: &str, width: f32, mut measure: impl FnMut(&str) -> f32) -> Vec<Vec<String>> {
    let mut out = Vec::new();
    for paragraph in text.lines() {
        let info = BidiInfo::new(paragraph, None);
        let Some(whole) = info.paragraphs.first() else {
            out.push(Vec::new());
            continue;
        };
        for (start, end) in break_lines(paragraph, width, &mut measure) {
            let (levels, runs) = info.visual_runs(whole, start..end);
            let mut line = Vec::new();
            for run in runs {
                if levels[run.start].is_rtl() {
                    line.extend(rtl_pieces(&paragraph[run]));
                } else {
                    line.push(paragraph[run].to_string());
                }
            }
            out.push(line);
        }
    }
    out
}

pub fn label(ui: &mut Ui, text: &str, look: Look) -> Response {
    if !text.chars().any(rtl_letter) {
        let mut rich = RichText::new(text).size(look.size).color(look.color);
        if look.strike {
            rich = rich.strikethrough();
        }
        return ui.add(Label::new(rich).wrap().selectable(true));
    }
    let font = FontId::proportional(look.size);
    let format = TextFormat {
        font_id: font.clone(),
        color: look.color,
        strikethrough: if look.strike {
            Stroke::new(1.0, look.color)
        } else {
            Stroke::NONE
        },
        ..Default::default()
    };
    let painter = ui.painter().clone();
    let lines = visual_lines(text, ui.available_width(), |s| {
        painter
            .layout_no_wrap(s.to_string(), font.clone(), look.color)
            .size()
            .x
    });
    let mut job = LayoutJob::default();
    for (i, line) in lines.iter().enumerate() {
        if i > 0 {
            job.append("\n", 0.0, format.clone());
        }
        for piece in line {
            job.append(piece, 0.0, format.clone());
        }
    }
    // Selecting would copy the text in visual order, so offer the original instead.
    let response = ui.add(Label::new(job).extend().sense(eframe::egui::Sense::click()));
    response.context_menu(|ui| {
        if ui.button("Copy text").clicked() {
            ui.ctx().copy_text(text.to_string());
            ui.close();
        }
    });
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(text: &str, width: f32) -> Vec<String> {
        visual_lines(text, width, |s| s.chars().count() as f32)
            .into_iter()
            .map(|l| l.join("|"))
            .collect()
    }

    #[test]
    fn left_to_right_text_is_untouched() {
        assert_eq!(lines("hello (world) 12", 99.0), ["hello (world) 12"]);
        assert_eq!(lines("a\n\nb", 99.0), ["a", "", "b"]);
    }

    #[test]
    fn hebrew_reads_from_the_right_and_keeps_numbers_and_english() {
        assert_eq!(lines("שלום לכולם", 99.0), ["לכולם| |שלום"]);
        assert_eq!(
            lines("שלום, מה נשמע? hello 123", 99.0),
            ["hello 123| |?|נשמע| |מה| |,|שלום"]
        );
        assert_eq!(lines("(דג)", 99.0), ["(|דג|)"]);
        // English first: the sentence runs left to right around the Hebrew.
        assert_eq!(lines("say שלום עולם now", 99.0), ["say |עולם| |שלום| now"]);
    }

    #[test]
    fn breaks_lines_before_reordering() {
        // The first words of the sentence belong on the first line.
        let l = lines("אחת שתיים שלוש ארבע", 10.0);
        assert_eq!(l.len(), 2);
        assert!(l[0].contains("אחת") && l[0].contains("שתיים"));
        assert!(l[1].contains("שלוש") && l[1].contains("ארבע"));
    }

    #[test]
    fn a_word_keeps_its_marks() {
        assert_eq!(lines("שָׁלוֹם", 99.0), ["שָׁלוֹם"]);
        assert_eq!(lines("", 99.0), Vec::<String>::new());
    }
}
