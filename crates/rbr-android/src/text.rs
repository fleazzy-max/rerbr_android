//! Text drawn by the renderer itself, because a View over a native surface cannot be trusted to be seen.
//!
//! The Java overlay (a `TextView` added with `addContentView`) is drawn into the same window surface the native side
//! presents to, so a full-screen native frame can erase it — which is exactly what happened: no frame-rate line, no
//! status line. Text that matters cannot depend on that, so it is drawn here as quads, one per lit pixel of a 3x5
//! font. No texture, so nothing here can exceed the adapter's 4096-pixel limit, and the arithmetic is testable on the
//! host.

/// A glyph: five rows, top to bottom, three bits each. Bit 2 is the left column, bit 0 the right.
type Glyph = [u8; 5];

/// The font: uppercase, digits, and the punctuation the status lines use. Lowercase is drawn as uppercase.
fn glyph(character: char) -> Option<Glyph> {
    let character = character.to_ascii_uppercase();
    Some(match character {
        ' ' => [0, 0, 0, 0, 0],
        'A' => [0b010, 0b101, 0b111, 0b101, 0b101],
        'B' => [0b110, 0b101, 0b110, 0b101, 0b110],
        'C' => [0b011, 0b100, 0b100, 0b100, 0b011],
        'D' => [0b110, 0b101, 0b101, 0b101, 0b110],
        'E' => [0b111, 0b100, 0b110, 0b100, 0b111],
        'F' => [0b111, 0b100, 0b110, 0b100, 0b100],
        'G' => [0b011, 0b100, 0b101, 0b101, 0b011],
        'H' => [0b101, 0b101, 0b111, 0b101, 0b101],
        'I' => [0b111, 0b010, 0b010, 0b010, 0b111],
        'J' => [0b001, 0b001, 0b001, 0b101, 0b010],
        'K' => [0b101, 0b101, 0b110, 0b101, 0b101],
        'L' => [0b100, 0b100, 0b100, 0b100, 0b111],
        'M' => [0b101, 0b111, 0b111, 0b101, 0b101],
        'N' => [0b110, 0b101, 0b101, 0b101, 0b101],
        'O' => [0b010, 0b101, 0b101, 0b101, 0b010],
        'P' => [0b110, 0b101, 0b110, 0b100, 0b100],
        'Q' => [0b010, 0b101, 0b101, 0b110, 0b011],
        'R' => [0b110, 0b101, 0b110, 0b101, 0b101],
        'S' => [0b011, 0b100, 0b010, 0b001, 0b110],
        'T' => [0b111, 0b010, 0b010, 0b010, 0b010],
        'U' => [0b101, 0b101, 0b101, 0b101, 0b011],
        'V' => [0b101, 0b101, 0b101, 0b101, 0b010],
        'W' => [0b101, 0b101, 0b111, 0b111, 0b101],
        'X' => [0b101, 0b101, 0b010, 0b101, 0b101],
        'Y' => [0b101, 0b101, 0b010, 0b010, 0b010],
        'Z' => [0b111, 0b001, 0b010, 0b100, 0b111],
        '0' => [0b111, 0b101, 0b101, 0b101, 0b111],
        '1' => [0b010, 0b110, 0b010, 0b010, 0b111],
        '2' => [0b110, 0b001, 0b010, 0b100, 0b111],
        '3' => [0b110, 0b001, 0b010, 0b001, 0b110],
        '4' => [0b101, 0b101, 0b111, 0b001, 0b001],
        '5' => [0b111, 0b100, 0b110, 0b001, 0b110],
        '6' => [0b011, 0b100, 0b111, 0b101, 0b111],
        '7' => [0b111, 0b001, 0b010, 0b010, 0b010],
        '8' => [0b111, 0b101, 0b111, 0b101, 0b111],
        '9' => [0b111, 0b101, 0b111, 0b001, 0b110],
        '.' => [0, 0, 0, 0, 0b010],
        ',' => [0, 0, 0, 0b010, 0b100],
        ':' => [0, 0b010, 0, 0b010, 0],
        ';' => [0, 0b010, 0, 0b010, 0b100],
        '-' => [0, 0, 0b111, 0, 0],
        '+' => [0, 0b010, 0b111, 0b010, 0],
        '=' => [0, 0b111, 0, 0b111, 0],
        '/' => [0b001, 0b001, 0b010, 0b100, 0b100],
        '\\' => [0b100, 0b010, 0b010, 0b001, 0b001],
        '"' => [0b101, 0b101, 0, 0, 0],
        '%' => [0b101, 0b001, 0b010, 0b100, 0b101],
        '(' => [0b001, 0b010, 0b010, 0b010, 0b001],
        ')' => [0b100, 0b010, 0b010, 0b010, 0b100],
        '#' => [0b101, 0b111, 0b101, 0b111, 0b101],
        '_' => [0, 0, 0, 0, 0b111],
        '!' => [0b010, 0b010, 0b010, 0, 0b010],
        '?' => [0b110, 0b001, 0b010, 0, 0b010],
        '\'' => [0b010, 0b010, 0, 0, 0],
        // Anything the font does not have, including the middle dot the status line uses, reads as a box.
        _ => [0b111, 0b101, 0b101, 0b101, 0b111],
    })
}

/// One lit pixel of a glyph, in normalised device coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pixel {
    /// The left edge and the bottom edge, then the size, all in NDC.
    pub x: f32,
    pub y: f32,
    pub size_x: f32,
    pub size_y: f32,
}

/// The lit pixels of `text`, laid out from `left` along a line, `scale` being the size of one pixel in NDC.
///
/// A character is four pixels wide including its gap and six tall, so a line of 40 characters at a scale of 0.02 is
/// 3.2 across and 0.12 up: it fits any phone's screen, which is what the status line needs.
/// A name as plain text the font can draw. A stage's file name carries the install's own spelling — `Maps\track-4`
/// — and a name from a folder may carry a quote; both would draw as the missing-glyph box, which reads as damage.
/// A backslash becomes a slash because it is a separator being shown, not an escape, and anything the font lacks
/// becomes `?` rather than a box.
pub fn plain(text: &str) -> String {
    text.chars()
        .map(|character| match character {
            '\\' => '/',
            '"' | '\'' => ' ',
            character if character.is_ascii_graphic() || character == ' ' => character,
            _ => '?',
        })
        .collect()
}

pub fn pixels(text: &str, left: f32, bottom: f32, scale_x: f32, scale_y: f32) -> Vec<Pixel> {
    let mut pixels = Vec::new();
    let lines: Vec<&str> = text.split('\n').collect();
    for (index, line) in lines.iter().enumerate() {
        // The first line sits at `bottom`; later lines go above it, one glyph height plus a gap apart.
        let baseline = bottom + (lines.len() - 1 - index) as f32 * 6.0 * scale_y;
        pixels.extend(line_pixels(line, left, baseline, scale_x, scale_y));
    }
    pixels
}

fn line_pixels(text: &str, left: f32, bottom: f32, scale_x: f32, scale_y: f32) -> Vec<Pixel> {
    let mut pixels = Vec::new();
    let mut x = left;
    for character in text.chars() {
        let glyph = glyph(character).unwrap_or_else(|| glyph('?').expect("the font has a question mark"));
        for (row, bits) in glyph.iter().enumerate() {
            for column in 0..3 {
                if bits & (1 << (2 - column)) != 0 {
                    pixels.push(Pixel {
                        x: x + column as f32 * scale_x,
                        // Row 0 is the top of the glyph, and NDC counts up from the bottom.
                        y: bottom + (4 - row) as f32 * scale_y,
                        size_x: scale_x,
                        size_y: scale_y,
                    });
                }
            }
        }
        x += 4.0 * scale_x;
    }
    pixels
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_space_lights_nothing() {
        for character in "ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789.,:;-+=/%()#_!?'".chars() {
            assert!(!pixels(&character.to_string(), 0.0, 0.0, 0.1, 0.1).is_empty(), "{character} draws nothing");
        }
    }

    #[test]
    fn a_space_lights_nothing_and_a_letter_lights_something() {
        assert_eq!(pixels(" ", 0.0, 0.0, 0.01, 0.01).len(), 0);
        assert!(!pixels("A", 0.0, 0.0, 0.01, 0.01).is_empty());
    }

    #[test]
    fn the_pixels_stay_inside_the_screen_for_a_long_line() {
        let line = "physics 100 hz - 1234.5 s simulated - body 0.00 m - no stage yet";
        let (left, bottom, scale_x, scale_y) = crate::render::text_layout(778.0, 360.0, line.chars().count(), 1);
        let pixels = pixels(line, left, bottom, scale_x, scale_y);
        assert!(pixels.iter().all(|pixel| pixel.x >= -1.0 && pixel.x + pixel.size_x <= 1.0), "x stays on screen");
        assert!(pixels.iter().all(|pixel| pixel.y >= -1.0 && pixel.y + pixel.size_y <= 1.0), "y stays on screen");
    }

    #[test]
    fn each_character_moves_the_line_along() {
        let one = pixels("A", 0.0, 0.0, 0.1, 0.1);
        let two = pixels("AA", 0.0, 0.0, 0.1, 0.1);
        assert_eq!(two.len(), one.len() * 2);
        let moved = two.iter().filter(|pixel| pixel.x >= 0.4).count();
        assert_eq!(moved, one.len(), "the second letter starts four pixels along");
    }

    /// A glyph as a 5-row by 3-column grid of lit pixels, which is what the GPU ends up drawing.
    fn rows(text: &str) -> Vec<[bool; 3]> {
        let mut grid = vec![[false; 3]; 5];
        for pixel in pixels(text, 0.0, 0.0, 1.0, 1.0) {
            let row = (4.0 - pixel.y).round();
            let column = pixel.x.round();
            if (0.0..5.0).contains(&row) && (0.0..3.0).contains(&column) {
                grid[row as usize][column as usize] = true;
            }
        }
        grid
    }

    #[test]
    fn a_stage_name_is_shown_as_plain_text() {
        // The phone showed `Maps\track-4` with a box where the backslash should be, and the box read as a fault.
        assert_eq!(plain("Maps\\track-4"), "Maps/track-4");
        assert_eq!(plain("\"A\" \'B\'"), " A   B ");
        assert_eq!(plain("Autiovaara II"), "Autiovaara II");
        // Anything else the font cannot draw becomes a question mark rather than a box.
        assert_eq!(plain("Säo"), "S?o");
    }

    #[test]
    fn every_character_of_a_plain_name_has_a_glyph() {
        for name in ["Maps\\track-4", "\"quoted\"", "track-101_O", "1-Autiovaara II", "a-z 0-9 .:/()"] {
            for character in plain(name).chars() {
                assert!(glyph(character).is_some(), "{character:?} has no glyph in {name:?}");
            }
        }
    }

    #[test]
    fn a_glyph_keeps_its_horizontal_strokes() {
        // 'H' is two uprights and a middle bar. If the bar is missing the glyph has turned into vertical bars, which
        // is what the phone showed: the rows were drawn touching each other and the bar was swallowed.
        assert_eq!(
            rows("H"),
            vec![
                [true, false, true],
                [true, false, true],
                [true, true, true],
                [true, false, true],
                [true, false, true]
            ]
        );
        // 'E' is a bar at the top, middle and bottom.
        assert_eq!(
            rows("E"),
            vec![
                [true, true, true],
                [true, false, false],
                [true, true, false],
                [true, false, false],
                [true, true, true]
            ]
        );
        // 'T' is a top bar with one stem: a glyph with no horizontal stroke would draw as a single column.
        assert_eq!(rows("T")[0], [true, true, true]);
        assert_eq!(rows("T")[4], [false, true, false]);
    }

    #[test]
    fn a_wide_scale_stretches_the_letters_along_the_line_only() {
        let square = pixels("M", 0.0, 0.0, 0.02, 0.02);
        let wide = pixels("M", 0.0, 0.0, 0.04, 0.02);
        assert_eq!(square.len(), wide.len(), "the same pixels, moved");
        let tallest = square.iter().map(|p| p.y).fold(f32::MIN, f32::max);
        assert_eq!(tallest, wide.iter().map(|p| p.y).fold(f32::MIN, f32::max), "the height does not change");
    }

    #[test]
    fn an_unknown_character_is_a_box_not_a_gap() {
        // The box glyph: three lit pixels on the top and bottom rows, two on the middle three.
        assert_eq!(pixels("\u{00b7}", 0.0, 0.0, 0.1, 0.1).len(), 3 + 2 + 2 + 2 + 3);
    }
}
