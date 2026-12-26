//! Goban's FF[4] subset. `XGOBANPL` counts the played moves on the first
//! variation; later nodes on that variation are review, not part of the result.
//! `XOGSID` is the numeric OGS game ID and is only present with `SO[OGS]`.

use super::{
    Annotation, Color, GameRecord, GameResult, Mark, Metadata, Move, NodeId, Player, RecordError,
    Setup,
};
use crate::{BoardSize, Rules};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::str::FromStr;

const MARKS: [(&str, Mark); 5] = [
    ("CR", Mark::Circle),
    ("MA", Mark::Cross),
    ("SL", Mark::Selected),
    ("SQ", Mark::Square),
    ("TR", Mark::Triangle),
];
const END: &str = "XGOBANPL";
const OGS_ID: &str = "XOGSID";

fn property(name: &str) -> RecordError {
    RecordError::Property(name.to_owned())
}

fn color_code(color: Color) -> &'static str {
    match color {
        Color::Black => "B",
        Color::White => "W",
    }
}

fn parse_color(value: &str) -> Option<Color> {
    match value {
        "B" => Some(Color::Black),
        "W" => Some(Color::White),
        _ => None,
    }
}

fn rules_name(rules: Rules) -> Option<&'static str> {
    match rules {
        Rules::Japanese => Some("Japanese"),
        Rules::Chinese => Some("Chinese"),
        Rules::Aga => Some("AGA"),
        Rules::Unsupported => None,
    }
}

fn valid_date(date: &str) -> bool {
    let [yyyy, mm, dd]: [&str; 3] = match date.as_bytes() {
        [y1, y2, y3, y4, b'-', m1, m2, b'-', d1, d2]
            if [y1, y2, y3, y4, m1, m2, d1, d2]
                .into_iter()
                .all(u8::is_ascii_digit) =>
        {
            [&date[..4], &date[5..7], &date[8..]]
        }
        _ => return false,
    };
    let year = yyyy.parse::<u16>().expect("four ASCII digits");
    let last_day = match mm {
        "01" | "03" | "05" | "07" | "08" | "10" | "12" => 31,
        "04" | "06" | "09" | "11" => 30,
        "02" if year.is_multiple_of(4)
            && (!year.is_multiple_of(100) || year.is_multiple_of(400)) =>
        {
            29
        }
        "02" => 28,
        _ => return false,
    };
    year != 0 && (1..=last_day).contains(&dd.parse::<u8>().expect("two ASCII digits"))
}

pub(super) fn validate_metadata(metadata: &Metadata) -> Result<(), RecordError> {
    for (name, player, rank) in [("PB", &metadata.black, "BR"), ("PW", &metadata.white, "WR")] {
        if player.name.is_empty() || player.name.contains('\0') {
            return Err(property(name));
        }
        if player
            .rank
            .as_ref()
            .is_some_and(|s| s.is_empty() || s.contains('\0'))
        {
            return Err(property(rank));
        }
    }
    if let Some(settings) = &metadata.engine_settings
        && (settings.is_empty()
            || settings.contains('\0')
            || matches!(metadata.source, super::Source::Ogs { .. }))
    {
        return Err(property("GC"));
    }
    if !valid_date(&metadata.played_date) {
        return Err(property("DT"));
    }
    if matches!(metadata.source, super::Source::Ogs { game_id: 0 }) {
        return Err(property(OGS_ID));
    }
    if rules_name(metadata.rules).is_none() {
        return Err(property("RU"));
    }
    if !metadata.komi.is_finite() {
        return Err(property("KM"));
    }
    if usize::from(metadata.handicap) > metadata.size.area() {
        return Err(property("HA"));
    }
    if let GameResult::Points { margin, .. } = metadata.result
        && (!margin.is_finite() || margin <= 0.0)
    {
        return Err(property("RE"));
    }
    Ok(())
}

fn natural<T: FromStr>(value: &str, name: &str) -> Result<T, RecordError> {
    if value.bytes().all(|b| b.is_ascii_digit()) {
        value.parse().map_err(|_| property(name))
    } else {
        Err(property(name))
    }
}

fn real(value: &str, name: &str) -> Result<f64, RecordError> {
    if value
        .trim_start_matches(['+', '-'])
        .bytes()
        .all(|b| b.is_ascii_digit() || b == b'.')
        && let Ok(n) = value.parse::<f64>()
        && n.is_finite()
    {
        return Ok(n);
    }
    Err(property(name))
}

fn result(value: &str) -> Result<GameResult, RecordError> {
    if value == "0" || value.eq_ignore_ascii_case("draw") {
        return Ok(GameResult::Draw);
    }
    let (winner, outcome) = value.split_once('+').ok_or_else(|| property("RE"))?;
    let winner = parse_color(winner).ok_or_else(|| property("RE"))?;
    match outcome {
        "R" | "Resign" => Ok(GameResult::Resignation { winner }),
        "T" | "Time" => Ok(GameResult::Timeout { winner }),
        _ => Ok(GameResult::Points {
            winner,
            margin: real(outcome, "RE")?,
        }),
    }
}

fn coordinate(size: BoardSize, value: &str) -> Result<usize, RecordError> {
    size.decode(value)
        .ok()
        .flatten()
        .ok_or(RecordError::Invalid("Invalid or off-board SGF point"))
}

fn points<'a>(
    size: BoardSize,
    values: impl IntoIterator<Item = &'a str>,
) -> Result<BTreeSet<usize>, RecordError> {
    let mut points = BTreeSet::new();
    for value in values {
        let (start, end) = value.split_once(':').unwrap_or((value, value));
        let a = coordinate(size, start)?;
        let b = coordinate(size, end)?;
        let n = size.side();
        if a % n > b % n || a / n > b / n {
            return Err(RecordError::Invalid("Reversed SGF point rectangle"));
        }
        for y in a / n..=b / n {
            for x in a % n..=b % n {
                if !points.insert(y * n + x) {
                    return Err(RecordError::Invalid("Duplicate SGF point"));
                }
            }
        }
    }
    Ok(points)
}

pub(super) fn normalize_comment(comment: &mut String) {
    if comment.contains(['\r', '\t', '\x0b', '\x0c']) {
        *comment = text_value(comment, false, false);
    }
}

fn text(raw: &str, simple: bool) -> String {
    text_value(raw, simple, true)
}

/// FF[4] `Text` preserves hard line breaks; `SimpleText` replaces them with spaces.
/// An escaped line break is a soft break in either type.
fn text_value(raw: &str, simple: bool, decode_escapes: bool) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        let (c, escaped) = if decode_escapes && c == '\\' {
            (
                chars.next().expect("lexer consumed an escaped character"),
                true,
            )
        } else {
            (c, false)
        };
        match c {
            '\r' | '\n' => {
                let other = if c == '\r' { '\n' } else { '\r' };
                let _ = chars.next_if_eq(&other);
                if !escaped {
                    out.push(if simple { ' ' } else { '\n' });
                }
            }
            '\t' | '\x0b' | '\x0c' => out.push(' '),
            _ => out.push(c),
        }
    }
    out
}

#[derive(Default)]
struct Properties<'a>(BTreeMap<&'a str, Vec<&'a str>>);

impl<'a> Properties<'a> {
    fn values(&mut self, name: &str) -> Vec<&'a str> {
        self.0.remove(name).unwrap_or_default()
    }

    fn optional(&mut self, name: &str) -> Result<Option<&'a str>, RecordError> {
        match self.values(name).as_slice() {
            [] => Ok(None),
            [value] => Ok(Some(value)),
            _ => Err(property(name)),
        }
    }

    fn required(&mut self, name: &str) -> Result<&'a str, RecordError> {
        self.optional(name)?.ok_or_else(|| property(name))
    }

    fn expect(&mut self, name: &str, expected: &str) -> Result<(), RecordError> {
        if self.required(name)? == expected {
            Ok(())
        } else {
            Err(property(name))
        }
    }

    fn player(&mut self, name: &str, rank: &str) -> Result<Player, RecordError> {
        Ok(Player {
            name: text(self.required(name)?, true),
            rank: self.optional(rank)?.map(|raw| text(raw, true)),
        })
    }

    fn source(&mut self) -> Result<super::Source, RecordError> {
        use super::Source;
        match self.required("SO")? {
            "Goban Offline" => Ok(Source::Offline),
            "Goban Remote" => Ok(Source::Remote),
            "OGS" => Ok(Source::Ogs {
                game_id: natural(self.required(OGS_ID)?, OGS_ID)?,
            }),
            _ => Err(property("SO")),
        }
    }

    fn annotations(mut self, size: BoardSize) -> Result<Annotation, RecordError> {
        let comment = self.optional("C")?.map(|raw| text(raw, false));
        let mut marks = BTreeMap::new();
        for (name, mark) in MARKS {
            for point in points(size, self.values(name))? {
                if marks.insert(point, mark).is_some() {
                    return Err(property(name));
                }
            }
        }
        let mut labels = BTreeMap::new();
        for raw in self.values("LB") {
            let (point, raw) = raw.split_once(':').ok_or_else(|| property("LB"))?;
            if labels
                .insert(coordinate(size, point)?, text(raw, true))
                .is_some()
            {
                return Err(property("LB"));
            }
        }
        if let Some((name, _)) = self.0.first_key_value() {
            return Err(property(name));
        }
        Ok(Annotation {
            comment,
            marks,
            labels,
        })
    }
}

struct Parser<'a> {
    input: &'a str,
    offset: usize,
}

impl<'a> Parser<'a> {
    fn advance(&mut self, bytes: usize) {
        self.input = &self.input[bytes..];
        self.offset += bytes;
    }

    fn peek(&mut self) -> Option<u8> {
        let rest = self.input.trim_ascii_start();
        self.advance(self.input.len() - rest.len());
        self.input.as_bytes().first().copied()
    }

    fn error(&self) -> RecordError {
        RecordError::Syntax {
            offset: self.offset,
        }
    }

    fn expect(&mut self, token: u8) -> Result<(), RecordError> {
        if self.peek() != Some(token) {
            return Err(self.error());
        }
        self.advance(1);
        Ok(())
    }

    fn value(&mut self) -> Result<&'a str, RecordError> {
        self.expect(b'[')?;
        let mut escaped = false;
        for (end, byte) in self.input.bytes().enumerate() {
            match byte {
                b']' if !escaped => {
                    let value = &self.input[..end];
                    self.advance(end + 1);
                    return Ok(value);
                }
                b'\\' if !escaped => escaped = true,
                _ => escaped = false,
            }
        }
        Err(self.error())
    }

    fn node(&mut self) -> Result<Properties<'a>, RecordError> {
        self.expect(b';')?;
        let mut props = Properties::default();
        while self.peek().is_some_and(|byte| byte.is_ascii_uppercase()) {
            let end = self
                .input
                .bytes()
                .take_while(u8::is_ascii_uppercase)
                .count();
            let name = &self.input[..end];
            self.advance(end);
            let mut values = vec![self.value()?];
            while self.peek() == Some(b'[') {
                values.push(self.value()?);
            }
            if props.0.insert(name, values).is_some() {
                return Err(property(name));
            }
        }
        Ok(props)
    }

    fn child(&mut self, record: &mut GameRecord, frame: &mut Frame) -> Result<(), RecordError> {
        let mut p = self.node()?;
        let (color, raw) = match (p.optional("B")?, p.optional("W")?) {
            (Some(raw), None) => (Color::Black, raw),
            (None, Some(raw)) => (Color::White, raw),
            _ => return Err(RecordError::Invalid("Expected exactly one B or W move")),
        };
        let size = record.metadata.size;
        let point = if raw.is_empty() {
            None
        } else {
            Some(coordinate(size, raw)?)
        };
        let movement = Move { color, point };
        let annotation = p.annotations(size)?;
        frame.parent = if frame.remaining == 0 {
            record.push_review(frame.parent, movement, annotation)
        } else {
            frame.remaining -= 1;
            record.push_played(movement, annotation)
        };
        Ok(())
    }
}

struct Frame {
    parent: NodeId,
    remaining: usize,
    branched: bool,
}

pub(super) fn read(bytes: &[u8]) -> Result<GameRecord, RecordError> {
    let input =
        std::str::from_utf8(bytes).map_err(|_| RecordError::Invalid("SGF must be UTF-8"))?;
    if input.contains('\0') {
        return Err(RecordError::Invalid("NUL in SGF"));
    }
    let mut parser = Parser { input, offset: 0 };
    parser.expect(b'(')?;
    let mut p = parser.node()?;
    p.expect("FF", "4")?;
    p.expect("GM", "1")?;
    p.expect("CA", "UTF-8")?;
    let size = BoardSize::new(natural(p.required("SZ")?, "SZ")?).map_err(|_| property("SZ"))?;
    let metadata = Metadata {
        black: p.player("PB", "BR")?,
        white: p.player("PW", "WR")?,
        played_date: p.required("DT")?.to_owned(),
        source: p.source()?,
        engine_settings: p.optional("GC")?.map(|raw| text(raw, false)),
        size,
        rules: Rules::from(p.required("RU")?.to_ascii_lowercase().as_str()),
        komi: real(p.required("KM")?, "KM")?,
        handicap: natural(p.optional("HA")?.unwrap_or("0"), "HA")?,
        result: result(p.required("RE")?)?,
    };
    let setup = Setup {
        black: points(size, p.values("AB"))?,
        white: points(size, p.values("AW"))?,
        to_play: parse_color(p.required("PL")?).ok_or_else(|| property("PL"))?,
    };
    let remaining = natural(p.required(END)?, END)?;
    let mut record = GameRecord::with_root(metadata, setup, p.annotations(size)?)?;
    let mut stack = vec![Frame {
        parent: GameRecord::ROOT,
        remaining,
        branched: false,
    }];
    while let Some(frame) = stack.last_mut() {
        match parser.peek() {
            Some(b';') if !frame.branched => parser.child(&mut record, frame)?,
            Some(b'(') => {
                parser.advance(1);
                frame.branched = true;
                let mut branch = Frame {
                    parent: frame.parent,
                    remaining: std::mem::take(&mut frame.remaining),
                    branched: false,
                };
                parser.child(&mut record, &mut branch)?;
                stack.push(branch);
            }
            Some(b')') => {
                if frame.remaining != 0 {
                    return Err(property(END));
                }
                parser.advance(1);
                let _ = stack.pop();
            }
            _ => return Err(parser.error()),
        }
    }
    if parser.peek().is_some() {
        return Err(parser.error());
    }
    Ok(record)
}

fn escaped(out: &mut String, text: &str, compose: bool) {
    for c in text.chars() {
        if matches!(c, '\\' | ']') || (compose && c == ':') {
            out.push('\\');
        }
        out.push(c);
    }
}

fn field(out: &mut String, name: &str, value: &str) {
    out.push_str(name);
    out.push('[');
    escaped(out, value, false);
    out.push(']');
}

fn write_point(out: &mut String, size: BoardSize, point: usize) -> Result<(), RecordError> {
    const AXIS: &[u8] = b"abcdefghijklmnopqrs";
    super::validate_point(size, point)?;
    let n = size.side();
    out.push(char::from(AXIS[point % n]));
    out.push(char::from(AXIS[point / n]));
    Ok(())
}

fn point_list(
    out: &mut String,
    name: &str,
    size: BoardSize,
    points: impl IntoIterator<Item = usize>,
) -> Result<(), RecordError> {
    let mut points = points.into_iter().peekable();
    if points.peek().is_some() {
        out.push_str(name);
    }
    for point in points {
        out.push('[');
        write_point(out, size, point)?;
        out.push(']');
    }
    Ok(())
}

fn write_annotations(
    out: &mut String,
    size: BoardSize,
    annotation: &Annotation,
) -> Result<(), RecordError> {
    if let Some(comment) = &annotation.comment {
        if comment.contains('\0') {
            return Err(property("C"));
        }
        field(out, "C", comment);
    }
    for (name, mark) in MARKS {
        point_list(
            out,
            name,
            size,
            annotation
                .marks
                .iter()
                .filter_map(|(&p, &m)| (m == mark).then_some(p)),
        )?;
    }
    if !annotation.labels.is_empty() {
        out.push_str("LB");
    }
    for (&point, label) in &annotation.labels {
        if label.contains('\0') {
            return Err(property("LB"));
        }
        out.push('[');
        write_point(out, size, point)?;
        out.push(':');
        escaped(out, label, true);
        out.push(']');
    }
    Ok(())
}

fn write_root(out: &mut String, record: &GameRecord) -> Result<(), RecordError> {
    use super::Source;
    let m = &record.metadata;
    write!(
        out,
        "FF[4]GM[1]CA[UTF-8]SZ[{}]{END}[{}]",
        m.size.side(),
        record.played_len
    )
    .expect("String writes are infallible");
    for (name, rank, player) in [("PB", "BR", &m.black), ("PW", "WR", &m.white)] {
        field(out, name, &player.name);
        if let Some(value) = &player.rank {
            field(out, rank, value);
        }
    }
    field(out, "DT", &m.played_date);
    if let Some(settings) = &m.engine_settings {
        field(out, "GC", settings);
    }
    match m.source {
        Source::Offline => out.push_str("SO[Goban Offline]"),
        Source::Remote => out.push_str("SO[Goban Remote]"),
        Source::Ogs { game_id } => {
            write!(out, "SO[OGS]{OGS_ID}[{game_id}]").expect("String writes are infallible");
        }
    }
    field(
        out,
        "RU",
        rules_name(m.rules).expect("validated in GameRecord"),
    );
    write!(out, "KM[{}]", m.komi).expect("String writes are infallible");
    if m.handicap != 0 {
        write!(out, "HA[{}]", m.handicap).expect("String writes are infallible");
    }
    match m.result {
        GameResult::Draw => write!(out, "RE[0]"),
        GameResult::Points { winner, margin } => write!(out, "RE[{}+{margin}]", color_code(winner)),
        GameResult::Resignation { winner } => write!(out, "RE[{}+R]", color_code(winner)),
        GameResult::Timeout { winner } => write!(out, "RE[{}+T]", color_code(winner)),
    }
    .expect("String writes are infallible");
    field(out, "PL", color_code(record.setup.to_play));
    point_list(out, "AB", m.size, record.setup.black.iter().copied())?;
    point_list(out, "AW", m.size, record.setup.white.iter().copied())
}

pub(super) fn write(record: &GameRecord) -> Result<String, RecordError> {
    let mut out = String::from("(");
    // A single child stays in the sequence. At a fork write the played child
    // first (if present), then each review child in insertion order.
    let mut pending = Vec::new();
    let mut current = Some(GameRecord::ROOT);
    let size = record.metadata.size;
    loop {
        if let Some(id) = current {
            let node = &record.nodes[id.0];
            out.push(';');
            if let Some(movement) = node.movement {
                out.push_str(color_code(movement.color));
                out.push('[');
                if let Some(point) = movement.point {
                    write_point(&mut out, size, point)?;
                }
                out.push(']');
            } else {
                write_root(&mut out, record)?;
            }
            write_annotations(&mut out, size, &node.annotation)?;
            let mut children = node
                .played_next
                .into_iter()
                .chain(node.review_children.iter().copied());
            if children.clone().count() > 1 {
                current = children.next();
                pending.push(children);
                out.push('(');
            } else {
                current = children.next();
            }
        } else {
            out.push(')');
            let Some(siblings) = pending.last_mut() else {
                break;
            };
            current = siblings.next();
            if current.is_some() {
                out.push('(');
            } else {
                let _ = pending.pop();
            }
        }
    }
    Ok(out)
}
