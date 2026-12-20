//! A PDF's text with where it stands on the page (US-23): the rows of each
//! page, top to bottom, each a list of words left to right with their
//! horizontal extent. A statement's columns tell what an amount is, which
//! plain text loses.

use pdf_extract::{MediaBox, OutputDev, OutputError, Transform};

/// A word, from its left edge `x0` to its right edge `x1`, in points.
#[derive(Debug, Clone, PartialEq)]
pub struct Word {
    pub x0: f64,
    pub x1: f64,
    pub text: String,
}

/// The words on one line of a page, left to right.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub page: u32,
    pub words: Vec<Word>,
}

impl Row {
    /// The row's words, one space between each.
    pub fn text(&self) -> String {
        let words: Vec<&str> = self.words.iter().map(|word| word.text.as_str()).collect();
        words.join(" ")
    }
}

/// The rows of every page of `pdf`, if it can be read. The reader panics on
/// some broken PDFs: that is a PDF it cannot read.
pub fn rows(pdf: &[u8]) -> Option<Vec<Row>> {
    std::panic::catch_unwind(|| {
        let document = pdf_extract::Document::load_mem(pdf).ok()?;
        if document.is_encrypted() {
            return None;
        }
        let mut words = Words::default();
        pdf_extract::output_doc(&document, &mut words).ok()?;
        words.end_word();
        Some(into_rows(words.placed))
    })
    .ok()
    .flatten()
}

/// A word as placed on its page: `y` from the top, and the font's size.
struct Placed {
    page: u32,
    y: f64,
    size: f64,
    word: Word,
}

/// Collects the characters of a document into words: a space, a gap or a
/// jump to another line ends one.
#[derive(Default)]
struct Words {
    page: u32,
    height: f64,
    current: Option<Placed>,
    placed: Vec<Placed>,
}

impl Words {
    fn end_word(&mut self) {
        if let Some(placed) = self.current.take() {
            self.placed.push(placed);
        }
    }
}

impl OutputDev for Words {
    fn begin_page(
        &mut self,
        page: u32,
        media_box: &MediaBox,
        _: Option<(f64, f64, f64, f64)>,
    ) -> Result<(), OutputError> {
        self.end_word();
        self.page = page;
        self.height = media_box.ury - media_box.lly;
        Ok(())
    }

    fn end_page(&mut self) -> Result<(), OutputError> {
        self.end_word();
        Ok(())
    }

    fn output_character(
        &mut self,
        trm: &Transform,
        width: f64,
        _spacing: f64,
        font_size: f64,
        char: &str,
    ) -> Result<(), OutputError> {
        let (x, y) = (trm.m31, self.height - trm.m32);
        // The font's size on the page: the side of a square as large as the
        // glyph's box, as pdf-extract's plain text has it.
        let sized_x = font_size * (trm.m11 + trm.m21);
        let sized_y = font_size * (trm.m12 + trm.m22);
        let size = (sized_x * sized_y).abs().sqrt();
        let end = x + width * size;
        if char.trim().is_empty() {
            self.end_word();
            return Ok(());
        }
        match &mut self.current {
            Some(placed)
                if (y - placed.y).abs() < size * 0.5
                    && x >= placed.word.x0
                    && x <= placed.word.x1 + size * 0.1 =>
            {
                placed.word.text.push_str(char);
                placed.word.x1 = end;
            }
            _ => {
                self.end_word();
                self.current = Some(Placed {
                    page: self.page,
                    y,
                    size,
                    word: Word {
                        x0: x,
                        x1: end,
                        text: char.to_string(),
                    },
                });
            }
        }
        Ok(())
    }

    fn begin_word(&mut self) -> Result<(), OutputError> {
        Ok(())
    }

    fn end_word(&mut self) -> Result<(), OutputError> {
        Ok(())
    }

    fn end_line(&mut self) -> Result<(), OutputError> {
        Ok(())
    }
}

/// The words in rows: those of a page whose lines lie within half the
/// font's size of each other share a row.
fn into_rows(mut placed: Vec<Placed>) -> Vec<Row> {
    placed.sort_by(|a, b| a.page.cmp(&b.page).then(a.y.total_cmp(&b.y)));
    let mut rows: Vec<(u32, f64, f64, Vec<Word>)> = Vec::new();
    for Placed {
        page,
        y,
        size,
        word,
    } in placed
    {
        match rows.last_mut() {
            Some((row_page, row_y, row_size, words))
                if *row_page == page && (y - *row_y).abs() < row_size.max(size) * 0.5 =>
            {
                words.push(word)
            }
            _ => rows.push((page, y, size, vec![word])),
        }
    }
    rows.into_iter()
        .map(|(page, _, _, mut words)| {
            words.sort_by(|a, b| a.x0.total_cmp(&b.x0));
            Row { page, words }
        })
        .collect()
}
