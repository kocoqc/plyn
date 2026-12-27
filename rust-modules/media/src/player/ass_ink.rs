//! **The viewer's colour pick on an AUTHORED ASS/SSA header** (pure): pure white is the default ink.
//!
//! A text subtitle's header is synthesized (`text_ass::header`) and carries the pick as its primary
//! colour. A track the file's author styled (an embedded ASS/SSA track, an ASS sidecar, a SubRip file
//! the server or a tool converted to ASS) arrives with its own `[V4+ Styles]`, and a converted
//! SubRip file is exactly the case the pick has to reach: its one style is plain white. The rule is
//! the same one the SubRip `<font color="#ffffff">` tag follows (`text_ass`): an author who wrote
//! pure white wrote the default ink, not a colour choice, so the viewer's colour pick takes it.
//!
//! [`recolour`] rewrites the `PrimaryColour` of every style whose primary is exactly white (alpha 0,
//! RGB `FFFFFF`, in any spelling libass's own `parse_int_header` reads: `&H00FFFFFF`, `&HFFFFFF`,
//! `&H00ffffff&`, `0x00FFFFFF`, or the SSA decimal `16777215`; a `$00FFFFFF` is not one, libass reads
//! it as 0) to the pick. The fields are found by the file's own `Format:` line, in whatever order it
//! lists them, and a header this module cannot read is returned as the file's bytes. A style with any other primary colour, every inline `\c` / `\1c`
//! override (an explicit white one included) and everything else in the header are left byte for
//! byte. The outline colour and thickness picks reach the same white-primary styles, but only
//! off their defaults (black, 2.0), so an untouched pick leaves an authored header exactly as
//! written; when either is written the style's shadow is zeroed with it, so the edge the viewer
//! set is even rather than the author's one-sided shadow over it. `SecondaryColour` is karaoke's pre-highlight colour: it follows
//! only when it is pure white too, so a style whose sweep runs between two different colours keeps
//! the colour it sweeps from, and one whose two are both white (the sweep invisible) stays one ink.
//!
//! The force-to-bottom pick rides the same controlled rewrite: with it on, every style's
//! `Alignment` moves to the bottom row of its column (coloured styles included — placement is
//! not ink), a whole script's inline `\\an`/`\\a` placement tags move with it, and the tags
//! that pin a cue to a point (`\\pos`, `\\move`, `\\org`, `\\clip`, `\\iclip`) are
//! dropped, signs and lyrics included. An embedded track's event packets are rewritten as the
//! renderer feeds them ([`force_bottom_event`]), never in the store, so turning the pick off
//! restores the file's own placement. A header or override block this module cannot read is
//! left as written.
//!
//! [`takes_colour`] is the same test as a fact: does the header carry a style the pick would reach?
//! The track classification publishes it so the Subtitles menu's Style page can say when the pick cannot show.
//!
//! The one place the result reaches libass is the track's source (`ass_source` for an embedded
//! track, `sidecar` for a script): it holds the file's own bytes and the recoloured copy the renderer
//! is given, and a change of pick swaps the track in place through the restyle path a text track
//! uses (`ass::restyles`). Greys are a draw-time tint and never reach this module
//! ([`text_style::header_tone`] normalizes them to white, which changes nothing here).

use super::text_style::{outline_colour, primary_colour, TextStyle};
use plx_plex::plex::session::{SubtitleOutlineTone, SubtitleOutlineWidth, SubtitleTone};

/// The picks an authored header can take: the text colour, the outline's colour and
/// thickness, and force-to-bottom, as [`TextStyle`] holds them. Kept apart from the whole
/// style so a size or position step does not rescan a header it cannot change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Picks {
    pub tone: SubtitleTone,
    pub outline_tone: SubtitleOutlineTone,
    pub outline_width: SubtitleOutlineWidth,
    /// Move every style and cue to the bottom row (see [`recolour`]).
    pub force_bottom: bool,
}

impl From<TextStyle> for Picks {
    fn from(style: TextStyle) -> Self {
        Self {
            tone: style.tone,
            outline_tone: style.outline_tone,
            outline_width: style.outline_width,
            force_bottom: style.force_bottom,
        }
    }
}

impl Default for Picks {
    fn default() -> Self {
        Self {
            tone: SubtitleTone::White,
            outline_tone: SubtitleOutlineTone::Black,
            outline_width: SubtitleOutlineWidth::DEFAULT,
            force_bottom: false,
        }
    }
}

/// One style line's colour and outline fields, as byte ranges of the header.
struct StyleColours {
    primary: Option<(usize, usize)>,
    secondary: Option<(usize, usize)>,
    outline_colour: Option<(usize, usize)>,
    outline: Option<(usize, usize)>,
    shadow: Option<(usize, usize)>,
    alignment: Option<(usize, usize)>,
    /// The section is `[V4 Styles]` (SSA), whose Alignment values are numbered the SSA way
    /// (1-3 bottom, 5-7 top, 9-11 middle), not the numpad way.
    ssa: bool,
}

/// Is the colour field `field` pure opaque white, read the way libass reads it (`parse_int_header` and
/// `mystrtou32_modulo` in `ass.c`)? A `&h` or `0x` prefix (either case) makes the digits hex, anything
/// else is decimal; then optional blanks, a sign, for hex an extra `0x`, and digits that wrap modulo
/// 2**32. The `$` prefix some ASS tools write is not read by libass (it yields 0, black).
fn is_white(field: &[u8]) -> bool {
    let field = field.trim_ascii();
    let (rest, radix) = match field {
        [b'&', b'h' | b'H', rest @ ..] | [b'0', b'x' | b'X', rest @ ..] => (rest, 16u32),
        _ => (field, 10),
    };
    let rest = rest.trim_ascii_start();
    let (rest, negative) = match rest {
        [b'+', rest @ ..] => (rest, false),
        [b'-', rest @ ..] => (rest, true),
        _ => (rest, false),
    };
    let rest = match rest {
        [b'0', b'x' | b'X', rest @ ..] if radix == 16 => rest,
        _ => rest,
    };
    let mut value: u32 = 0;
    let mut any = false;
    for &b in rest {
        let Some(d) = (b as char).to_digit(radix) else { break };
        value = value.wrapping_mul(radix).wrapping_add(d);
        any = true;
    }
    if negative {
        value = value.wrapping_neg();
    }
    any && value == 0x00FF_FFFF
}

/// The columns a `Format:` line names, by index, and the field count.
struct Columns {
    primary: Option<usize>,
    secondary: Option<usize>,
    outline_colour: Option<usize>,
    outline: Option<usize>,
    shadow: Option<usize>,
    alignment: Option<usize>,
    count: usize,
}

fn columns(line: &[u8]) -> Option<Columns> {
    let names: Vec<&[u8]> = line.split(|&b| b == b',').map(|n| n.trim_ascii()).collect();
    let at = |want: &str| names.iter().position(|n| n.eq_ignore_ascii_case(want.as_bytes()));
    Some(Columns {
        primary: at("PrimaryColour"),
        secondary: at("SecondaryColour"),
        outline_colour: at("OutlineColour"),
        outline: at("Outline"),
        shadow: at("Shadow"),
        alignment: at("Alignment"),
        count: names.len(),
    })
}

/// The colour fields of a `Style:` line starting at `base` (the first byte after the colon):
/// the `count` comma-separated fields, the last one running to the end of the line.
fn style_colours(line: &[u8], base: usize, cols: &Columns, ssa: bool) -> Option<StyleColours> {
    let mut starts = vec![0usize];
    for (i, &b) in line.iter().enumerate() {
        if b == b',' && starts.len() < cols.count {
            starts.push(i + 1);
        }
    }
    if starts.len() < cols.count {
        return None;
    }
    let span = |field: usize| {
        let from = starts[field];
        let to = starts.get(field + 1).map_or(line.len(), |next| next - 1);
        (base + from, base + to)
    };
    Some(StyleColours {
        primary: cols.primary.map(span),
        secondary: cols.secondary.map(span),
        outline_colour: cols.outline_colour.map(span),
        outline: cols.outline.map(span),
        shadow: cols.shadow.map(span),
        alignment: cols.alignment.map(span),
        ssa,
    })
}

/// Walk the style sections of `header` and call `each` with every style's colour fields.
fn for_each_style(header: &[u8], mut each: impl FnMut(&[u8], StyleColours)) {
    let mut in_styles = false;
    let mut ssa = false;
    let mut cols: Option<Columns> = None;
    let mut at = 0;
    while at < header.len() {
        let end = header[at..].iter().position(|&b| b == b'\n').map_or(header.len(), |n| at + n + 1);
        let line = &header[at..end];
        let text = line.trim_ascii_start();
        let skipped = line.len() - text.len();
        if text.first() == Some(&b'[') {
            let name = text.trim_ascii_end();
            in_styles = [&b"[V4+ Styles]"[..], b"[V4 Styles]", b"[V4++ Styles]"].iter().any(|s| name.eq_ignore_ascii_case(s));
            ssa = name.eq_ignore_ascii_case(b"[V4 Styles]");
            cols = None;
        } else if in_styles {
            if let Some(rest) = strip_key(text, b"Format:") {
                cols = columns(rest);
            } else if let (Some(rest), Some(cols)) = (strip_key(text, b"Style:"), &cols) {
                let base = at + skipped + (text.len() - rest.len());
                if let Some(colours) = style_colours(rest, base, cols, ssa) {
                    each(header, colours);
                }
            }
        }
        at = end;
    }
}

fn strip_key<'a>(text: &'a [u8], key: &[u8]) -> Option<&'a [u8]> {
    (text.len() >= key.len() && text[..key.len()].eq_ignore_ascii_case(key)).then(|| &text[key.len()..])
}

/// Does `header` hold a style whose primary colour is pure white: one the viewer's colour pick would
/// take? An image-free track with no such style (every style coloured by its author) shows the pick
/// nowhere.
pub fn takes_colour(header: &[u8]) -> bool {
    let mut found = false;
    for_each_style(header, |h, s| {
        found |= s.primary.is_some_and(|span| is_white(&h[span.0..span.1]));
    });
    found
}

/// `header` with every white-primary style's colours set to the picks (and, when force-to-bottom
/// is on, every style and inline cue moved to the bottom row), or `None` when nothing changes
/// (every pick is at its default or a grey, or no style is white-primary and nothing is placed
/// above the bottom): the caller keeps the file's own bytes. The text colour follows
/// [`SubtitleTone::text_rgb8`] as before.
/// The outline colour and thickness are written only off their defaults, so an untouched pick
/// leaves an authored header byte for byte; when either is written the style's shadow is zeroed
/// with it, because a viewer setting the outline asks for an even edge, not the author's
/// one-sided shadow over it.
pub fn recolour(header: &[u8], picks: Picks) -> Option<Vec<u8>> {
    let ink = picks.tone.text_rgb8().map(|_| primary_colour(picks.tone));
    let outline_ink = (picks.outline_tone != SubtitleOutlineTone::Black).then(|| outline_colour(picks.outline_tone));
    let outline_width = (picks.outline_width != SubtitleOutlineWidth::DEFAULT).then(|| {
        let units = picks.outline_width.units();
        if units.fract() == 0.0 { format!("{}", units as u32) } else { format!("{units}") }
    });
    if ink.is_none() && outline_ink.is_none() && outline_width.is_none() && !picks.force_bottom {
        return None;
    }
    let mut edits: Vec<((usize, usize), String)> = Vec::new();
    for_each_style(header, |h, s| {
        // Force-to-bottom reaches every style, coloured or not: placement is not ink.
        if picks.force_bottom {
            if let Some(span) = s.alignment {
                if let Some(bottom) = bottom_alignment(&h[span.0..span.1], s.ssa) {
                    edits.push((span, bottom.to_string()));
                }
            }
        }
        let Some(primary) = s.primary.filter(|span| is_white(&h[span.0..span.1])) else {
            return;
        };
        if let Some(ink) = &ink {
            edits.push((primary, ink.clone()));
            if let Some(secondary) = s.secondary.filter(|r| is_white(&h[r.0..r.1])) {
                edits.push((secondary, ink.clone()));
            }
        }
        if let (Some(outline_ink), Some(span)) = (&outline_ink, s.outline_colour) {
            edits.push((span, outline_ink.clone()));
        }
        if let (Some(outline_width), Some(span)) = (&outline_width, s.outline) {
            edits.push((span, outline_width.clone()));
        }
        if (outline_ink.is_some() || outline_width.is_some()) && s.shadow.is_some() {
            edits.push((s.shadow.unwrap(), "0".to_string()));
        }
    });
    if edits.is_empty() && !picks.force_bottom {
        return None;
    }
    let edited = !edits.is_empty();
    // libass honours any `Format:` column order, so a field may follow one it precedes here:
    // splice in offset order, and a field that would start before the previous edit ended (overlapping
    // columns a malformed header could produce) is left as the file wrote it, never sliced backwards
    edits.sort_by_key(|(span, _)| *span);
    let mut out = Vec::with_capacity(header.len() + edits.len() * 4);
    let mut at = 0;
    for ((from, to), value) in edits {
        if from < at || to < from || to > header.len() {
            continue;
        }
        out.extend_from_slice(&header[at..from]);
        // keep the field's own padding, replace the value it spelled
        let field = &header[from..to];
        let lead = field.len() - field.trim_ascii_start().len();
        let trail = field.len() - field.trim_ascii_end().len();
        out.extend_from_slice(&field[..lead]);
        out.extend_from_slice(value.as_bytes());
        out.extend_from_slice(&field[field.len() - trail..]);
        at = to;
    }
    out.extend_from_slice(&header[at..]);
    if picks.force_bottom {
        // A whole script (a sidecar) also carries its cues: their inline placement tags move
        // with the styles. An embedded header has no events, so this finds nothing there; its
        // packets are rewritten as the renderer feeds them ([`force_bottom_event`]).
        if let Some(moved) = force_bottom_inline(&out, true) {
            return Some(moved);
        }
    }
    edited.then_some(out)
}

/// The bottom-row Alignment value for a style field that names a middle or top row, keeping
/// its column, or `None` when it already names the bottom row (or nothing readable: a header
/// this module cannot read is left as the file wrote it). ASS numbers alignments numpad-style
/// (7/8/9 top, 4/5/6 middle, 1/2/3 bottom); SSA (`[V4 Styles]`) numbers them 5/6/7 top and
/// 9/10/11 middle over the same 1/2/3 bottom.
fn bottom_alignment(field: &[u8], ssa: bool) -> Option<u8> {
    let value: u8 = std::str::from_utf8(field.trim_ascii()).ok()?.parse().ok()?;
    match (ssa, value) {
        (false, 4..=9) => Some((value - 1) % 3 + 1),
        (true, 5..=7) => Some(value - 4),
        (true, 9..=11) => Some(value - 8),
        _ => None,
    }
}

/// One embedded event packet with its inline placement forced to the bottom row, or `None`
/// when nothing in it places the cue elsewhere (the caller feeds the file's own bytes).
pub fn force_bottom_event(payload: &[u8]) -> Option<Vec<u8>> {
    force_bottom_inline(payload, false)
}

/// `bytes` with every override block's placement tags forced to the bottom row, or `None`
/// when no block places a cue elsewhere. `script` restricts the scan to the `[Events]`
/// section when the bytes carry one, so a style or font name is never read as a cue; a packet
/// (`script` false) is scanned whole. `\an4`-`\an9` become their bottom-row column, the SSA
/// `\a5`-`\a11` likewise, and `\pos`, `\move`, `\org`, `\clip` and `\iclip` are dropped:
/// an absolute position, a rotation origin or a clip rectangle authored for a sign would
/// otherwise hold the moved cue where it was, or clip it away. Everything else — colours,
/// karaoke, transforms — is copied byte for byte, and a block this cannot read (no closing
/// brace) is left as written.
fn force_bottom_inline(bytes: &[u8], script: bool) -> Option<Vec<u8>> {
    let start = if script { events_start(bytes).unwrap_or(0) } else { 0 };
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    out.extend_from_slice(&bytes[..start]);
    let mut changed = false;
    let mut i = start;
    while i < bytes.len() {
        // An escaped brace is literal text, not a block.
        if bytes[i] == b'{' && (i == 0 || bytes[i - 1] != b'\\') {
            if let Some(close) = bytes[i + 1..].iter().position(|&b| b == b'}') {
                let inner = &bytes[i + 1..i + 1 + close];
                match force_bottom_block(inner) {
                    Some(moved) => {
                        changed = true;
                        out.push(b'{');
                        out.extend_from_slice(&moved);
                        out.push(b'}');
                    }
                    None => out.extend_from_slice(&bytes[i..=i + 1 + close]),
                }
                i += close + 2;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    changed.then_some(out)
}

/// Where a script's `[Events]` section begins, if it has one.
fn events_start(bytes: &[u8]) -> Option<usize> {
    let mut at = 0;
    while at < bytes.len() {
        let end = bytes[at..].iter().position(|&b| b == b'\n').map_or(bytes.len(), |n| at + n + 1);
        if bytes[at..end].trim_ascii().eq_ignore_ascii_case(b"[Events]") {
            return Some(at);
        }
        at = end;
    }
    None
}

/// One override block's inside, placement forced to the bottom; `None` when it places
/// nothing elsewhere. Tags are read linearly, so a placement tag nested in a `\t(...)`
/// transform is reached too.
fn force_bottom_block(inner: &[u8]) -> Option<Vec<u8>> {
    let mut out: Vec<u8> = Vec::with_capacity(inner.len());
    let mut changed = false;
    let mut i = 0;
    while i < inner.len() {
        if inner[i] != b'\\' {
            out.push(inner[i]);
            i += 1;
            continue;
        }
        let name_start = i + 1;
        let mut name_end = name_start;
        while name_end < inner.len() && inner[name_end].is_ascii_alphabetic() {
            name_end += 1;
        }
        let name = &inner[name_start..name_end];
        if [b"pos".as_slice(), b"move", b"org", b"clip", b"iclip"]
            .iter()
            .any(|tag| name.eq_ignore_ascii_case(tag))
            && inner.get(name_end) == Some(&b'(')
        {
            // Drop the tag and its parenthesised arguments, nested parens counted.
            let mut depth = 0i32;
            let mut j = name_end;
            while j < inner.len() {
                match inner[j] {
                    b'(' => depth += 1,
                    b')' => {
                        depth -= 1;
                        if depth == 0 {
                            j += 1;
                            break;
                        }
                    }
                    _ => {}
                }
                j += 1;
            }
            changed = true;
            i = j;
            continue;
        }
        if name.eq_ignore_ascii_case(b"an") {
            if let Some(&digit) = inner.get(name_end).filter(|d| (b'4'..=b'9').contains(d)) {
                out.extend_from_slice(b"\\an");
                out.push(b'1' + (digit - b'1') % 3);
                changed = true;
                i = name_end + 1;
                continue;
            }
        }
        if name.eq_ignore_ascii_case(b"a") {
            let digits: Vec<u8> = inner[name_end..].iter().take(2).copied().take_while(|d| d.is_ascii_digit()).collect();
            if let Ok(value) = std::str::from_utf8(&digits).unwrap_or("").parse::<u8>() {
                if let Some(bottom) = bottom_alignment(value.to_string().as_bytes(), true) {
                    out.extend_from_slice(b"\\a");
                    out.push(b'0' + bottom);
                    changed = true;
                    i = name_end + digits.len();
                    continue;
                }
            }
        }
        out.extend_from_slice(&inner[i..name_end.max(i + 1)]);
        i = name_end.max(i + 1);
    }
    changed.then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const YELLOW: &str = "&H001AE6FF";

    fn picks(tone: SubtitleTone) -> Picks {
        Picks { tone, ..Picks::default() }
    }

    fn script(styles: &[&str]) -> Vec<u8> {
        let mut s = String::from("[Script Info]\nScriptType: v4.00+\n\n[V4+ Styles]\nFormat: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\n");
        for style in styles {
            s.push_str(style);
            s.push('\n');
        }
        s.push_str("\n[Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\nDialogue: 0,0:00:01.00,0:00:04.00,Default,,0,0,0,,{\\c&HFFFFFF&}Hello\n");
        s.into_bytes()
    }

    fn style(name: &str, primary: &str, secondary: &str) -> String {
        format!("Style: {name},Arial,48,{primary},{secondary},&H00000000,&H80000000,0,0,0,0,100,100,0,0,1,2,1,2,10,10,10,1")
    }

    fn text(bytes: &[u8]) -> String {
        String::from_utf8(bytes.to_vec()).unwrap()
    }

    #[test]
    fn every_spelling_of_pure_opaque_white_is_the_default_ink() {
        // libass's `parse_int_header`: a `&h`/`0x` prefix then hex, else decimal; the digits wrap modulo 2**32
        for white in ["&H00FFFFFF", "&H00ffffff", "&HFFFFFF", "&H00FFFFFF&", "&hFFFFFF", "0x00FFFFFF", "0X00ffffff", "16777215", "+16777215", "&H100FFFFFF", " &H00FFFFFF "] {
            assert!(is_white(white.as_bytes()), "{white:?}");
        }
        // not white: another colour, a transparent or half-transparent white, an off-white, nothing at all,
        // and the `$` prefix other ASS tools write, which libass reads as decimal zero (black)
        for other in ["$00FFFFFF", "&H00FFFFFE", "&H01FFFFFF", "&H80FFFFFF", "&HFFFFFFFF", "&H00FF0000", "16777214", "4294967295", "-16777215", "&H", "", "white"] {
            assert!(!is_white(other.as_bytes()), "{other:?}");
        }
    }

    #[test]
    fn a_white_primary_takes_the_pick_and_every_other_style_is_left_as_it_was() {
        let header = script(&[
            &style("Default", "&H00FFFFFF", "&H000000FF"),
            &style("Blue", "&H00FF0000", "&H00FFFFFF"),
            &style("Sign", "&H00FFFFFF", "&H00FFFFFF"),
            &style("Faded", "&H80FFFFFF", "&H00FFFFFF"),
        ]);
        let out = text(&recolour(&header, picks(SubtitleTone::Yellow)).expect("two styles are white"));
        let lines: Vec<&str> = out.lines().filter(|l| l.starts_with("Style:")).collect();
        assert!(lines[0].starts_with(&format!("Style: Default,Arial,48,{YELLOW},&H000000FF,")), "{}", lines[0]);
        assert!(lines[1].starts_with("Style: Blue,Arial,48,&H00FF0000,&H00FFFFFF,"), "a blue primary stays blue, and its white secondary stays: {}", lines[1]);
        assert!(lines[2].starts_with(&format!("Style: Sign,Arial,48,{YELLOW},{YELLOW},")), "both white: one ink: {}", lines[2]);
        assert!(lines[3].starts_with("Style: Faded,Arial,48,&H80FFFFFF,&H00FFFFFF,"), "a translucent white is the author's choice: {}", lines[3]);
        // everything else is byte for byte: outlines, shadows, the events and their inline white override
        let strip = |s: &str| s.lines().filter(|l| !l.starts_with("Style: Default") && !l.starts_with("Style: Sign")).collect::<Vec<_>>().join("\n");
        assert_eq!(strip(&out), strip(&text(&header)));
        assert!(out.contains("Style: Default,Arial,48,&H001AE6FF,&H000000FF,&H00000000,&H80000000,0,0,0,0,100,100,0,0,1,2,1,2,10,10,10,1"));
        assert!(out.contains("{\\c&HFFFFFF&}Hello"), "an inline override, an explicit white one too, is never touched");
    }

    #[test]
    fn nothing_changes_for_white_a_grey_or_a_track_with_no_white_style() {
        let white = script(&[&style("Default", "&H00FFFFFF", "&H00FFFFFF")]);
        for tone in [SubtitleTone::White, SubtitleTone::Silver, SubtitleTone::Grey, SubtitleTone::Charcoal] {
            assert_eq!(recolour(&white, picks(tone)), None, "{tone:?} is a draw-time tint, not a header colour");
        }
        let coloured = script(&[&style("Default", "&H0000FFFF", "&H00FFFFFF")]);
        assert_eq!(recolour(&coloured, picks(SubtitleTone::Yellow)), None, "no white primary, nothing for the pick to take");
        assert!(takes_colour(&white) && !takes_colour(&coloured));
    }

    #[test]
    fn the_rewrite_is_idempotent_and_the_file_is_never_what_is_rewritten_twice() {
        let header = script(&[&style("Default", "&H00FFFFFF", "&H00FFFFFF"), &style("Alt", "&H00FFFFFF", "&H0000FF00")]);
        let once = recolour(&header, picks(SubtitleTone::Yellow)).unwrap();
        assert_eq!(recolour(&once, picks(SubtitleTone::Yellow)), None, "yellow is not white: a second pass finds nothing");
        assert!(!takes_colour(&once), "the pick has been taken");
    }

    #[test]
    fn ssa_v4_styles_decimal_colours_crlf_and_padding_are_read_and_kept() {
        let ssa = "[Script Info]\r\nScriptType: v4.00\r\n\r\n[V4 Styles]\r\nFormat: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, TertiaryColour, BackColour, Bold\r\nStyle: Default, Arial, 20, 16777215, 255, 0, 0, 0\r\nStyle: Red,Arial,20,255,255,0,0,0\r\n\r\n[Events]\r\nDialogue: Marked=0,0:00:01.00,0:00:02.00,Default,,0,0,0,,Hi\r\n";
        let out = text(&recolour(ssa.as_bytes(), picks(SubtitleTone::Yellow)).unwrap());
        assert!(out.contains("Style: Default, Arial, 20, &H001AE6FF, 255, 0, 0, 0\r\n"), "{out:?}");
        assert!(out.contains("Style: Red,Arial,20,255,255,0,0,0\r\n"));
        assert_eq!(out.replace("&H001AE6FF", "16777215"), ssa);
    }

    /// libass honours ANY `Format:` column order, so a style's two white colours can sit in the opposite
    /// order to the one `recolour` found them in: the splice must not assume the primary comes first.
    #[test]
    fn a_format_line_may_put_secondary_before_primary_and_every_case_is_rewritten() {
        let swapped = |styles: &[&str]| {
            let mut s = String::from("[V4+ Styles]\nFormat: Name, Fontname, Fontsize, SecondaryColour, PrimaryColour, OutlineColour, BackColour\n");
            for style in styles {
                s.push_str(style);
                s.push('\n');
            }
            s.push_str("\n[Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\nDialogue: 0,0:00:01.00,0:00:04.00,A,,0,0,0,,Hi\n");
            s.into_bytes()
        };
        let line = |name: &str, secondary: &str, primary: &str| format!("Style: {name},Arial,48,{secondary},{primary},&H00000000,&H80000000");
        // both white (the case that used to panic), only the primary white, only the secondary white
        let out = text(&recolour(&swapped(&[&line("A", "&H00FFFFFF", "&H00FFFFFF")]), picks(SubtitleTone::Yellow)).expect("both are white"));
        assert!(out.contains(&format!("Style: A,Arial,48,{YELLOW},{YELLOW},&H00000000,")), "{out}");
        let out = text(&recolour(&swapped(&[&line("B", "&H000000FF", "&H00FFFFFF")]), picks(SubtitleTone::Yellow)).expect("the primary is white"));
        assert!(out.contains(&format!("Style: B,Arial,48,&H000000FF,{YELLOW},")), "{out}");
        assert_eq!(recolour(&swapped(&[&line("C", "&H00FFFFFF", "&H0000FFFF")]), picks(SubtitleTone::Yellow)), None, "a coloured primary: the pick takes nothing");
        // several styles, mixed
        let many = swapped(&[&line("A", "&H00FFFFFF", "&H00FFFFFF"), &line("B", "&H000000FF", "&H00FFFFFF"), &line("C", "&H00FFFFFF", "&H0000FFFF")]);
        let out = text(&recolour(&many, picks(SubtitleTone::Yellow)).unwrap());
        assert_eq!(out.matches(YELLOW).count(), 3, "{out}");
        assert!(out.contains("Style: C,Arial,48,&H00FFFFFF,&H0000FFFF,"), "{out}");
    }

    /// A subtitle file's content must never crash playback: whatever the header says, `recolour` and
    /// `takes_colour` return, and an unsure header comes back as the file's own bytes (`None`).
    #[test]
    fn hostile_headers_never_panic_and_an_unsure_header_is_left_as_the_file_wrote_it() {
        let good = script(&[&style("Default", "&H00FFFFFF", "&H00FFFFFF")]);
        let cases: [&[u8]; 10] = [
            b"[V4+ Styles]\nFormat: PrimaryColour\nStyle: &H00FFFFFF",
            b"[V4+ Styles]\nFormat: SecondaryColour, PrimaryColour\nStyle: &H00FFFFFF",
            b"[V4+ Styles]\nFormat: Name, PrimaryColour, SecondaryColour\nStyle: A,&H00FFFFFF",
            b"[V4+ Styles]\nFormat: Name, PrimaryColour, PrimaryColour\nStyle: A,&H00FFFFFF,&H000000FF",
            b"[V4+ Styles]\nFormat: Name, SecondaryColour\nStyle: A,&H00FFFFFF\n",
            b"[V4+ Styles]\r\nFormat: Name, PrimaryColour, SecondaryColour\r\nStyle: A,&H00FFFFFF,&H00FFFFFF\r\nStyle:\r\nStyle: ,,\r\n",
            b"[V4+ Styles]\nFormat: Name, PrimaryColour\nFormat: Name, SecondaryColour, PrimaryColour\nStyle: A,&H00FFFFFF,&H00FFFFFF\n",
            b"[V4+ Styles]\nFormat:\nFormat:,,,,\nStyle:,,,,\n[V4+ Styles]\n[V4+ Styles]",
            b"[V4+ Styles",
            b"\xff\xfe\x00[V4+ Styles]\nFormat: PrimaryColour\x00\nStyle: \xff,\x80\n",
        ];
        for case in cases {
            let _ = takes_colour(case);
            let _ = recolour(case, picks(SubtitleTone::Yellow));
        }
        // a duplicate Format line: the later one decides the columns, as in libass
        let dup = b"[V4+ Styles]\nFormat: Name, PrimaryColour\nFormat: Name, SecondaryColour, PrimaryColour\nStyle: A,&H00FFFFFF,&H00FFFFFF\n";
        assert!(recolour(dup, picks(SubtitleTone::Yellow)).is_some());
        // no colour column at all: nothing to take
        let none = b"[V4+ Styles]\nFormat: Name, Fontname\nStyle: A,Arial\n";
        assert_eq!(recolour(none, picks(SubtitleTone::Yellow)), None);
        // every prefix of a good header, and a deterministic scramble of its bytes
        for end in 0..=good.len() {
            let _ = recolour(&good[..end], picks(SubtitleTone::Yellow));
            let _ = takes_colour(&good[..end]);
        }
        let mut seed = 0x2545_F491_4F6C_DD1Du64;
        for _ in 0..4000 {
            let mut bytes = good.clone();
            for _ in 0..4 {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                let at = (seed >> 33) as usize % bytes.len();
                bytes[at] = match (seed >> 20) & 7 {
                    0 => b',',
                    1 => b'\n',
                    2 => b'\r',
                    3 => b':',
                    4 => b'&',
                    _ => (seed >> 8) as u8,
                };
            }
            let _ = recolour(&bytes, picks(SubtitleTone::Yellow));
            let _ = takes_colour(&bytes);
        }
    }

    #[test]
    fn only_a_styles_section_is_read() {
        // a Format/Style look-alike in the events, and a header with no styles section at all
        let events = "[Script Info]\n\n[Events]\nFormat: Name, PrimaryColour\nStyle: Default,&H00FFFFFF\n";
        assert!(!takes_colour(events.as_bytes()));
        assert_eq!(recolour(b"", picks(SubtitleTone::Yellow)), None);
        assert_eq!(recolour(b"[V4+ Styles]\nStyle: Default,Arial\n", picks(SubtitleTone::Yellow)), None, "a style line before any Format line has no columns");
    }

    #[test]
    fn an_outline_pick_reaches_white_primary_styles_and_zeroes_their_shadow() {
        let header = script(&[
            &style("Default", "&H00FFFFFF", "&H000000FF"),
            &style("Blue", "&H00FF0000", "&H00FFFFFF"),
        ]);
        // defaults change nothing, even with a grey text tone
        assert_eq!(recolour(&header, Picks::default()), None);
        let red_thin = Picks {
            tone: SubtitleTone::White,
            outline_tone: SubtitleOutlineTone::Red,
            outline_width: SubtitleOutlineWidth::from_halves(1),
            force_bottom: false,
        };
        let out = text(&recolour(&header, red_thin).expect("the white style takes the outline"));
        let lines: Vec<&str> = out.lines().filter(|l| l.starts_with("Style:")).collect();
        // OutlineColour red opaque, Outline 0.5, Shadow 0 (was 1); primary stays white
        assert!(lines[0].contains("&H00FFFFFF,&H000000FF,&H001A1AE6,&H80000000,0,0,0,0,100,100,0,0,1,0.5,0,2,10,10,10,1"), "{}", lines[0]);
        assert!(lines[1].contains("&H00FF0000,&H00FFFFFF,&H00000000,&H80000000,0,0,0,0,100,100,0,0,1,2,1,2,10,10,10,1"), "a coloured primary keeps its outline and shadow: {}", lines[1]);
        // width alone (colour at default) also reaches the style and zeroes the shadow
        let thick = Picks { outline_width: SubtitleOutlineWidth::from_halves(8), ..Picks::default() };
        let out = text(&recolour(&header, thick).expect("the white style takes the width"));
        let line = out.lines().find(|l| l.starts_with("Style: Default")).unwrap();
        assert!(line.contains(",1,4,0,2,10,10,10,1"), "{line}");
        assert!(line.contains("&H00000000"), "the outline colour is the file's own: {line}");
    }

    #[test]
    fn force_bottom_moves_every_style_and_inline_cue_to_the_bottom_row() {
        let mut header = script(&[
            &style("Default", "&H00FFFFFF", "&H00FFFFFF"),
            &style("Sign", "&H0000FFFF", "&H00FFFFFF"),
        ]);
        // Sign style alignment 8 (the style() helper writes 2; patch the Sign line)
        let text0 = text(&header).replace("Style: Sign,Arial,48,&H0000FFFF,&H00FFFFFF,&H00000000,&H80000000,0,0,0,0,100,100,0,0,1,2,1,2,10,10,10,1",
            "Style: Sign,Arial,48,&H0000FFFF,&H00FFFFFF,&H00000000,&H80000000,0,0,0,0,100,100,0,0,1,2,1,8,10,10,10,1");
        header = text0.into_bytes();
        // a dialogue with inline placement of every kind, beside literal braces and colour
        let mut script = text(&header);
        script.push_str("Dialogue: 0,0:00:05.00,0:00:08.00,Sign,,0,0,0,,{\\an7\\pos(100,80)\\clip(0,0,1920,200)}Top sign\n");
        script.push_str("Dialogue: 0,0:00:09.00,0:00:10.00,Default,,0,0,0,,{\\move(960,100,960,900,0,500)\\c&H0000FF&}Moving \\{not a block\\}\n");
        let picks = Picks { force_bottom: true, ..Picks::default() };
        let out = text(&recolour(script.as_bytes(), picks).expect("placement moves"));
        assert!(out.contains(",1,2,1,2,10,10,10,1"), "Sign alignment 8 becomes 2 even though its ink is coloured: {out}");
        assert!(out.contains("{\\an1}Top sign"), "an7 becomes an1, pos and clip dropped: {out}");
        assert!(out.contains("{\\c&H0000FF&}Moving \\{not a block\\}"), "move dropped, colour and literal braces kept: {out}");
        // off: nothing changes
        assert_eq!(recolour(script.as_bytes(), Picks::default()), None);
        // already bottom: nothing changes
        let bottom = script.replace("\\an7", "\\an1");
        let bottom = bottom.replace(",1,2,1,8,10,10,10,1", ",1,2,1,2,10,10,10,1");
        let bottom = bottom.replace("\\pos(100,80)\\clip(0,0,1920,200)", "");
        let bottom = bottom.replace("\\move(960,100,960,900,0,500)", "");
        assert_eq!(recolour(bottom.as_bytes(), picks), None, "a bottom script is left byte for byte");
    }

    #[test]
    fn force_bottom_event_rewrites_a_packet_and_leaves_a_bottom_one_alone() {
        let packet = b"3,0,Sign,,0,0,0,,{\\an9\\org(10,10)\\frz30}Sign";
        assert_eq!(force_bottom_event(packet).unwrap(), b"3,0,Sign,,0,0,0,,{\\an3\\frz30}Sign");
        assert_eq!(force_bottom_event(b"0,0,Default,,0,0,0,,{\\i1}Hello"), None);
        assert_eq!(force_bottom_event(b"0,0,Default,,0,0,0,,{\\a6}SSA top").unwrap(),
            b"0,0,Default,,0,0,0,,{\\a2}SSA top");
        assert_eq!(force_bottom_event(b"0,0,Default,,0,0,0,,{\\alpha&H80&}Faded"), None, "alpha is not alignment");
        assert_eq!(force_bottom_event(b"0,0,Default,,0,0,0,,{\\an8 unclosed"), None, "unreadable block left as written");
    }

    #[test]
    fn force_bottom_reads_ssa_alignment_numbers_in_a_v4_header() {
        let ssa = "[V4 Styles]\nFormat: Name, Fontname, Fontsize, PrimaryColour, Alignment\nStyle: Top,Arial,20,255,6\nStyle: Mid,Arial,20,255,10\nStyle: Low,Arial,20,255,2\n";
        let picks = Picks { force_bottom: true, ..Picks::default() };
        let out = text(&recolour(ssa.as_bytes(), picks).unwrap());
        assert!(out.contains("Style: Top,Arial,20,255,2\n"), "{out}");
        assert!(out.contains("Style: Mid,Arial,20,255,2\n"), "{out}");
        assert!(out.contains("Style: Low,Arial,20,255,2\n"), "{out}");
    }
}
