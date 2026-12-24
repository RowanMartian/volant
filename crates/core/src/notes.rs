//! Notes: text on a page, and what's drawn over it. The page is always
//! [`WIDTH`] wide, so a line around a word stays around that word.

use crate::json::{self, Obj, Value};

/// How wide a note's page is.
pub const WIDTH: f64 = 720.0;
/// The most a note may take, as it's saved.
pub const MOST: usize = 16 << 20;

/// What's drawn with. Its colours are by number, as they differ in the dark.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Pen,
    /// Wide, and seen through.
    Marker,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stroke {
    pub tool: Tool,
    pub color: u8,
    pub width: f64,
    /// Where it went, and how hard it was pressed (0 to 1).
    pub points: Vec<[f64; 3]>,
}

/// How many colours there are.
pub const COLORS: u8 = 6;
/// In light, and in dark.
pub const PALETTE: [[&str; 2]; COLORS as usize] = [["#1d1d1f", "#f5f5f7"], ["#0078f0", "#3ea2ff"], ["#e5372b", "#ff6259"], ["#1f9d48", "#3ddc68"], ["#e08a00", "#ffb340"], ["#8a4bf0", "#b18aff"]];
/// How wide each of the three nibs is, for a pen.
pub const NIBS: [f64; 3] = [2.0, 4.0, 8.0];
/// A marker is this much wider than a pen.
pub const MARKER: f64 = 5.0;

impl Stroke {
    /// Its number in the palette and its points, thinned: what tells nothing new goes.
    pub fn tidy(&mut self) {
        let mut kept: Vec<[f64; 3]> = Vec::with_capacity(self.points.len());
        for (i, p) in self.points.iter().enumerate() {
            let far = kept.last().is_none_or(|l| (l[0] - p[0]).hypot(l[1] - p[1]) >= 0.8);
            if far || i + 1 == self.points.len() {
                kept.push(*p);
            }
        }
        self.points = kept;
    }

    /// Whether it passes within `r` of a place.
    pub fn is_at(&self, x: f64, y: f64, r: f64) -> bool {
        let r = r + self.width / 2.0;
        let near = |a: &[f64; 3], b: &[f64; 3]| {
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let len = dx * dx + dy * dy;
            let t = if len > 0.0 { (((x - a[0]) * dx + (y - a[1]) * dy) / len).clamp(0.0, 1.0) } else { 0.0 };
            (a[0] + t * dx - x).hypot(a[1] + t * dy - y) <= r
        };
        match &self.points[..] {
            [] => false,
            [one] => near(one, one),
            all => all.windows(2).any(|w| near(&w[0], &w[1])),
        }
    }

    pub fn bottom(&self) -> f64 {
        self.points.iter().fold(0.0, |b, p| p[1].max(b)) + self.width
    }

    /// How wide it is where it was pressed this hard.
    pub fn width_at(&self, pressure: f64) -> f64 {
        if self.tool == Tool::Marker { self.width } else { self.width * (0.45 + 1.1 * pressure) }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Note {
    pub id: u64,
    pub text: String,
    pub ink: Vec<Stroke>,
    pub edited: u64,
    pub pinned: bool,
}

impl Note {
    /// Its first line that says something.
    pub fn title(&self) -> String {
        let line = self.text.lines().map(str::trim).find(|l| !l.is_empty());
        line.map(|l| l.chars().take(80).collect()).unwrap_or_else(|| if self.ink.is_empty() { "New Note" } else { "Drawing" }.into())
    }

    /// What comes after the title, in a line.
    pub fn more(&self) -> String {
        let rest: Vec<&str> = self.text.lines().map(str::trim).filter(|l| !l.is_empty()).skip(1).collect();
        match rest.join(" ").chars().take(120).collect::<String>() {
            t if !t.is_empty() => t,
            _ if self.ink.is_empty() || self.title() == "Drawing" => "No more text".into(),
            _ => "With a drawing".into(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.text.trim().is_empty() && self.ink.is_empty()
    }

    pub fn save(&self) -> String {
        Obj::new().num("edited", self.edited).bool("pinned", self.pinned).str("text", &self.text).raw("ink", &ink_json(&self.ink)).done()
    }

    pub fn load(id: u64, text: &str) -> Option<Self> {
        let v = json::parse(text)?;
        Some(Note {
            id,
            text: v.str_at("text")?.to_string(),
            ink: v.get("ink").map(ink).unwrap_or_default(),
            edited: num(v.get("edited")) as u64,
            pinned: v.get("pinned") == Some(&Value::Bool(true)),
        })
    }
}

fn num(v: Option<&Value>) -> f64 {
    if let Some(Value::Num(n)) = v { if n.is_finite() { *n } else { 0.0 } } else { 0.0 }
}

/// Drawings as they're saved: [tool, colour, width ×10, [x ×10, y ×10, pressure ×100, …]].
pub fn ink_json(ink: &[Stroke]) -> String {
    json::array(ink.iter().map(|s| {
        let points = s.points.iter().flat_map(|p| [(p[0] * 10.0).round(), (p[1] * 10.0).round(), (p[2] * 100.0).round()]).map(|n| (n as i64).to_string());
        json::array([(s.tool as u8).to_string(), s.color.to_string(), ((s.width * 10.0).round() as i64).to_string(), json::array(points)])
    }))
}

/// The drawings in a value like that. What isn't one is left out.
pub fn ink(v: &Value) -> Vec<Stroke> {
    v.as_array()
        .iter()
        .filter_map(|s| {
            let s = s.as_array();
            let points: Vec<[f64; 3]> = s.get(3)?.as_array().chunks_exact(3).map(|p| [num(p.first()) / 10.0, num(p.get(1)) / 10.0, (num(p.get(2)) / 100.0).clamp(0.0, 1.0)]).filter(|p| p[0].abs() < 1e5 && p[1].abs() < 1e6).collect();
            let tool = if num(s.first()) == 1.0 { Tool::Marker } else { Tool::Pen };
            (!points.is_empty()).then(|| Stroke { tool, color: (num(s.get(1)) as u8).min(COLORS - 1), width: (num(s.get(2)) / 10.0).clamp(0.5, 100.0), points })
        })
        .collect()
}

/// Pinned ones first, then the newest; only those with these words in them.
pub fn sorted<'a>(all: &'a [Note], words: &str) -> Vec<&'a Note> {
    let words: Vec<String> = words.to_lowercase().split_whitespace().map(String::from).collect();
    let mut found: Vec<&Note> = all.iter().filter(|n| words.is_empty() || { let t = n.text.to_lowercase(); words.iter().all(|w| t.contains(w)) }).collect();
    found.sort_by_key(|n| (!n.pinned, std::cmp::Reverse(n.edited), std::cmp::Reverse(n.id)));
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line() -> Stroke {
        Stroke { tool: Tool::Pen, color: 2, width: 4.0, points: vec![[10.0, 10.0, 0.5], [10.2, 10.1, 0.5], [110.0, 10.0, 1.0]] }
    }

    #[test]
    fn notes_come_back_as_they_were() {
        let mut s = line();
        s.tidy();
        assert_eq!(s.points.len(), 2);
        let n = Note { id: 5, text: "Shopping\n\n\"milk\" & <eggs>\tå".into(), ink: vec![s, Stroke { tool: Tool::Marker, color: 5, width: 20.0, points: vec![[0.5, 3.0, 0.5]] }], edited: 99, pinned: true };
        assert_eq!(Note::load(5, &n.save()).unwrap(), n);
        assert_eq!((n.title().as_str(), n.more().as_str()), ("Shopping", "\"milk\" & <eggs>\tå"));
        assert!(Note::load(1, "nonsense").is_none());
        assert!(ink(&json::parse("[[0,9,40,[1,2]],[0,200,1e9,[10,20,300]],7]").unwrap()) == [Stroke { tool: Tool::Pen, color: 5, width: 100.0, points: vec![[1.0, 2.0, 1.0]] }]);
    }

    #[test]
    fn an_eraser_finds_lines_where_they_go() {
        let s = line();
        assert!(s.is_at(60.0, 11.0, 0.0) && s.is_at(60.0, 20.0, 9.0) && !s.is_at(60.0, 20.0, 5.0) && !s.is_at(130.0, 10.0, 5.0));
    }

    #[test]
    fn pinned_first_then_newest() {
        let n = |id, edited, pinned, text: &str| Note { id, edited, pinned, text: text.into(), ..Note::default() };
        let all = [n(1, 10, false, "Plan the trip"), n(2, 30, false, "Books"), n(3, 5, true, "Trip packing")];
        let ids = |w| sorted(&all, w).iter().map(|n| n.id).collect::<Vec<_>>();
        assert_eq!(ids(""), [3, 2, 1]);
        assert_eq!(ids("trip P"), [3, 1]);
    }
}
