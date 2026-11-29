//! The browser's widget: places on the left, the list in the middle, the
//! selected item on the right, and the keyboard or a question over them
//! when one is open. It draws a [`Screen`] and turns touches into
//! [`Input`]s; it never touches the library itself.

use crate::export::{
    ExportBits, ExportInput, ExportPanel, ExportPhase, ExportRange, StemsBy, EXPORT_RATES,
};
use crate::state::{
    Button, Filter, Input, Key, Modal, Row, Screen, Sort, Source, ON_CARD, SOURCES,
};
use mpfree_library::{AudioFormat, Kind, Place};
use mpfree_ui::draw;
use mpfree_ui::sizes::TextRole;
use mpfree_ui::{Align, Color, EventKind, FontId, PaintCx, Rect, Target, Touch, Widget};

/// The places column's width.
pub const PLACES_W: i32 = 220;
/// The selected item's column's width.
pub const DETAIL_W: i32 = 420;
/// Narrower than this, the browser takes its narrow form (beside the Pads
/// tab's pad bank): slimmer places and selected item, so the list keeps
/// room for names.
pub const NARROW_BELOW: i32 = 1000;
/// The narrow form's places column.
pub const NARROW_PLACES_W: i32 = 176;
/// The narrow form's selected item column.
pub const NARROW_DETAIL_W: i32 = 290;
/// A list row's height (finger sized).
pub const ROW_H: i32 = 52;
const HEAD_H: i32 = 56;
const FOOT_H: i32 = 52;
const STATUS_H: i32 = 30;
const PLACE_H: i32 = 50;
/// New project at the foot of the places column, and the gap above it.
const NEW_PROJECT_H: i32 = 52;
const NEW_PROJECT_GAP: i32 = 12;
const BUTTON_H: i32 = 56;
/// Movement before a touch on the list counts as a drag, not a tap: 14 px,
/// or more where Prefs' "A drag starts after" asks for more.
fn drag() -> i32 {
    mpfree_ui::Thresholds::now().tap.max(14)
}

/// Where everything is, for drawing and for touches alike.
struct Geo {
    places: Rect,
    list: Rect,
    detail: Rect,
    head: Rect,
    back: Rect,
    path: Rect,
    list_buttons: Vec<(Button, Rect)>,
    rows: Rect,
    filters: Vec<(Filter, Rect)>,
    /// The Search and order chips, at the foot's right.
    search: Rect,
    sort: Rect,
    status: Rect,
    /// `Screen::list_note`'s two lines above the filters (empty without).
    list_note: Rect,
    place_rows: Vec<Rect>,
    /// New project, at the foot of the places column (`Screen::new_project`).
    new_project: Option<Rect>,
    /// The ejected SD card's place (`Screen::card_ejected`): its tick, its
    /// two lines and Use the card again, in the middle of the list.
    ejected: Option<Ejected>,
    detail_buttons: Vec<(Button, Rect)>,
    detail_body: Rect,
    /// The pad map under a sound, when the Selected column has room.
    map: Option<MapGeo>,
}

/// Where the ejected card's words go: the tick's circle, the title, the
/// line under it and the button.
struct Ejected {
    tick: Rect,
    title: Rect,
    line: Rect,
    again: Rect,
}

impl Ejected {
    /// In the middle of the list's rows, as drawn (B2c, board 7c).
    fn new(rows: Rect) -> Ejected {
        let h = 72 + 16 + 34 + 12 + 48 + 26 + 52;
        let top = rows.y + (rows.h - h).max(0) / 2;
        let mid = rows.x + rows.w / 2;
        let tick = Rect::new(mid - 36, top, 72, 72);
        let title = Rect::new(rows.x, tick.bottom() + 16, rows.w, 34);
        let line = Rect::new(rows.x + 24, title.bottom() + 12, rows.w - 48, 48);
        let w = 56 + 10 * Button::UseCardAgain.label().len() as i32;
        let again = Rect::new(mid - w / 2, line.bottom() + 26, w, 52);
        Ejected {
            tick,
            title,
            line,
            again,
        }
    }
}

/// The pad map's places: its heading, its arrows and its 16 pads (pad 1,
/// bottom left, first), as the MPC's pads lie.
struct MapGeo {
    head: Rect,
    prev: Rect,
    next: Rect,
    cells: Vec<Rect>,
}

/// The pad map's height: its heading and four rows of fingertip pads.
const MAP_HEAD_H: i32 = 44;
const MAP_CELL_H: i32 = 54;
const MAP_GAP: i32 = 6;
const MAP_H: i32 = 8 + MAP_HEAD_H + 4 * MAP_CELL_H + 3 * MAP_GAP;

fn map_geo(r: Rect) -> MapGeo {
    let (_, r) = r.take_top(8);
    let (head, grid) = r.take_top(MAP_HEAD_H);
    let (next, rest) = head.take_right(56);
    let (_, rest) = rest.take_right(8);
    let (prev, head) = rest.take_right(56);
    let cw = (grid.w - 3 * MAP_GAP) / 4;
    let cells = (0..16)
        .map(|i| {
            let (col, row) = (i % 4, 3 - i / 4);
            Rect::new(
                grid.x + col * (cw + MAP_GAP),
                grid.y + 2 + row * (MAP_CELL_H + MAP_GAP),
                cw,
                MAP_CELL_H,
            )
        })
        .collect();
    MapGeo {
        head,
        prev: prev.inset_xy(0, 4),
        next: next.inset_xy(0, 4),
        cells,
    }
}

/// Room for `Screen::list_note`: two lines of small words.
const LIST_NOTE_H: i32 = 46;

fn card_body(r: Rect) -> Rect {
    draw::card_head(r).1
}

impl Geo {
    fn new(r: Rect, s: &Screen) -> Geo {
        let gap = 12;
        let (places_w, detail_w) = if r.w < NARROW_BELOW {
            (NARROW_PLACES_W, NARROW_DETAIL_W)
        } else {
            (PLACES_W, DETAIL_W)
        };
        let (places, rest) = r.take_left(places_w);
        let (_, rest) = rest.take_left(gap);
        let (detail, rest) = rest.take_right(detail_w);
        let (_, list) = rest.take_right(gap);
        // Places.
        let pb = card_body(places);
        let (pb, new_project) = if s.new_project {
            let (b, rest) = pb.take_bottom(NEW_PROJECT_H);
            (rest.take_bottom(NEW_PROJECT_GAP).1, Some(b))
        } else {
            (pb, None)
        };
        let gaps = |k: usize, src: &Source| {
            k > 0 && matches!(src, Source::Recent | Source::Place(Place::Trash))
        };
        // The rows close up a little when New project needs their room.
        let n = s.sources.len() as i32;
        let gap_h = 14
            * s.sources
                .iter()
                .enumerate()
                .filter(|(k, &i)| gaps(*k, &SOURCES[i]))
                .count() as i32;
        let pitch = PLACE_H.min((pb.h - gap_h) / n.max(1)).max(36);
        let mut place_rows = Vec::new();
        let mut y = pb.y;
        for (k, &i) in s.sources.iter().enumerate() {
            if gaps(k, &SOURCES[i]) {
                y += 14;
            }
            place_rows.push(Rect::new(pb.x, y, pb.w, pitch - 4));
            y += pitch;
        }
        // List.
        let inner = list.inset(12);
        let (head, body) = inner.take_top(HEAD_H);
        let (status, body) = body.take_bottom(STATUS_H);
        let (foot, rows) = body.take_bottom(FOOT_H);
        let (list_note, rows) = if s.list_note.is_some() {
            rows.take_bottom(LIST_NOTE_H)
        } else {
            (Rect::new(rows.x, rows.bottom(), rows.w, 0), rows)
        };
        let (back, head_rest) = head.take_left(if s.can_go_back { 56 } else { 0 });
        let mut list_buttons = Vec::new();
        let mut right = head_rest;
        for b in s.list_buttons.iter().rev() {
            let w = 26 + 12 * b.label().len() as i32;
            let (br, r2) = right.take_right(w);
            list_buttons.push((*b, br.inset_xy(0, 6)));
            right = r2.take_right(8).1;
        }
        list_buttons.reverse();
        let path = right.inset_xy(if s.can_go_back { 10 } else { 4 }, 0);
        // Chips sized to their words, so the filters and the Search and
        // order chips fit the list's foot on the MPC's screen.
        let chip_w = |label: &str| 26 + 10 * label.len() as i32;
        let mut filters = Vec::new();
        let mut x = foot.x;
        for &f in &s.filters {
            let w = chip_w(f.label());
            filters.push((f, Rect::new(x, foot.y + 8, w, foot.h - 12)));
            x += w + 8;
        }
        let (sort, rest) = foot.take_right(chip_w(s.sort.label()));
        let sort = Rect::new(sort.x, foot.y + 8, sort.w, foot.h - 12);
        let (_, rest) = rest.take_right(8);
        let (search, _) = rest.take_right(chip_w("Search"));
        let search = Rect::new(search.x, foot.y + 8, search.w, foot.h - 12);
        // A filter chip that would run under Search is left out (the
        // narrow form has room for fewer).
        filters.retain(|(_, fr)| fr.right() <= search.x - 8);
        // Detail. Under a sound, the pad map takes the middle and the
        // buttons go three across (the full width only).
        let db = card_body(detail);
        let map_on = s.pad_map.is_some() && r.w >= NARROW_BELOW;
        let n = s.detail.buttons.len() as i32;
        let cols = if map_on { 3 } else { 2 };
        let lines = (n + cols - 1) / cols;
        let (btns, body) = db.take_bottom(lines * (BUTTON_H + 8));
        let (body, map) = if map_on {
            let (m, rest) = body.take_bottom(MAP_H);
            (rest, Some(map_geo(m)))
        } else {
            (body, None)
        };
        let bw = (btns.w - 8 * (cols - 1)) / cols;
        let detail_buttons = s
            .detail
            .buttons
            .iter()
            .enumerate()
            .map(|(i, b)| {
                let (c, l) = (i as i32 % cols, i as i32 / cols);
                (
                    *b,
                    Rect::new(
                        btns.x + c * (bw + 8),
                        btns.y + 8 + l * (BUTTON_H + 8),
                        bw,
                        BUTTON_H,
                    ),
                )
            })
            .collect();
        Geo {
            places,
            list,
            detail,
            head,
            back,
            path,
            list_buttons,
            rows,
            filters,
            search,
            sort,
            status,
            list_note,
            place_rows,
            new_project,
            ejected: (s.card_ejected && SOURCES.get(s.source) == Some(&Source::Place(Place::Card)))
                .then(|| Ejected::new(rows)),
            detail_buttons,
            detail_body: body,
            map,
        }
    }

    fn visible(&self) -> usize {
        (self.rows.h / ROW_H).max(1) as usize
    }

    fn row_rect(&self, k: usize) -> Rect {
        Rect::new(
            self.rows.x,
            self.rows.y + k as i32 * ROW_H,
            self.rows.w - 10,
            ROW_H - 4,
        )
    }
}

/// The keyboard's keys, row by row (lower case; Shift gives capitals).
const KEY_ROWS: [&str; 4] = ["1234567890-", "qwertyuiop()", "asdfghjkl&_", "zxcvbnm,.'"];

struct Keys {
    card: Rect,
    field: Rect,
    title: Rect,
    keys: Vec<(Key, Rect)>,
    /// Save as's Save to, when it shows (the SD card plan's screen 4a).
    drives: Option<Drives>,
}

/// Save to's row under the name: its label, a button for each drive, and
/// the line under them.
struct Drives {
    label: Rect,
    card: Rect,
    stick: Rect,
    note: Rect,
}

/// The keyboard over the browser; with `save_to`, Save as's Save to row
/// and its line between the name and the keys, which are that much
/// shorter.
fn keyboard_geo(r: Rect, save_to: bool) -> Keys {
    let card = Rect::new(r.x + 40, r.y + 30, r.w - 80, r.h - 60);
    let inner = card.inset(20);
    let (title, rest) = inner.take_top(30);
    let (field, rest) = rest.take_top(64);
    let (drives, rest) = if save_to {
        let (_, rest) = rest.take_top(10);
        // A drive's button is a dialog button: 64 px (layout spec 1a's
        // Normal), the keys under it still 64 px or more.
        let (row, rest) = rest.take_top(64);
        let (_, rest) = rest.take_top(6);
        let (note, rest) = rest.take_top(22);
        let (label, buttons) = row.take_left(102);
        let w = (buttons.w - 12) / 2;
        let d = Drives {
            label,
            card: Rect::new(buttons.x, buttons.y, w, buttons.h),
            stick: Rect::new(buttons.right() - w, buttons.y, w, buttons.h),
            note: Rect::new(buttons.x, note.y, buttons.w, note.h),
        };
        (Some(d), rest.take_top(10).1)
    } else {
        (None, rest.take_top(16).1)
    };
    let kb = rest;
    let rows = 5;
    let kh = (kb.h - (rows - 1) * 8) / rows;
    let kw = (kb.w - 11 * 8) / 12;
    // The widest row, 12 keys: the number row and its Backspace fill it,
    // so Backspace is a whole key wide (layout spec 1a: a text key is
    // 64 px or more), not what the centred row left over.
    let full = 12 * kw + 11 * 8;
    let left = kb.x + (kb.w - full) / 2;
    let mut keys = Vec::new();
    for (ri, row) in KEY_ROWS.iter().enumerate() {
        let y = kb.y + ri as i32 * (kh + 8);
        let n = row.chars().count() as i32 + if ri == 3 { 2 } else { 0 };
        let mut x = if ri == 0 {
            left
        } else {
            kb.x + (kb.w - (n * kw + (n - 1) * 8)) / 2
        };
        if ri == 3 {
            keys.push((Key::Shift, Rect::new(x, y, kw * 2 + 8, kh)));
            x += 2 * (kw + 8);
        }
        for c in row.chars() {
            keys.push((Key::Char(c), Rect::new(x, y, kw, kh)));
            x += kw + 8;
        }
        if ri == 0 {
            keys.push((Key::Backspace, Rect::new(x, y, left + full - x, kh)));
        }
    }
    let y = kb.y + 4 * (kh + 8);
    let w3 = kw * 3 + 16;
    keys.push((Key::Cancel, Rect::new(kb.x, y, w3, kh)));
    keys.push((
        Key::Space,
        Rect::new(kb.x + w3 + 8, y, kb.w - 2 * (w3 + 8), kh),
    ));
    keys.push((Key::Done, Rect::new(kb.right() - w3, y, w3, kh)));
    Keys {
        card,
        field,
        title,
        keys,
        drives,
    }
}

/// Whether the keyboard asks Save as's Save to (screen 4a).
fn save_to_of(m: &Modal) -> Option<&crate::state::SaveTo> {
    match m {
        Modal::Keyboard {
            purpose: crate::state::Purpose::SaveAs(Some(to)),
            ..
        } => Some(to),
        _ => None,
    }
}

/// "41.2 GB free", "650 MB free"; nothing until the worker has looked.
fn free_words(bytes: Option<u64>) -> Option<String> {
    let b = bytes? as f64;
    Some(if b >= 1e9 {
        format!("{:.1} GB free", b / 1e9)
    } else {
        format!("{:.0} MB free", b / 1e6)
    })
}

/// Save as's Save to (the SD card plan's screen 4a): "Save to", the SD
/// card's button (its MPFree / Projects and room) and the USB stick's,
/// the one picked outlined in the accent, and the line under them.
fn paint_save_to(cx: &mut PaintCx, d: &Drives, to: &crate::state::SaveTo) {
    let t = cx.theme.clone();
    cx.text(
        FontId::Sans,
        t.size_small,
        d.label,
        Align::Left,
        t.text_dim,
        "Save to",
    );
    let card_words = match free_words(to.rooms.card) {
        Some(f) => format!("MPFree / Projects \u{b7} {f}"),
        None => "MPFree / Projects".to_string(),
    };
    let stick_words = free_words(to.rooms.stick).unwrap_or_default();
    for (r, name, words, picked, card) in [
        (d.card, "SD card", card_words, to.card, true),
        (d.stick, "USB stick", stick_words, !to.card, false),
    ] {
        cx.canvas.fill_round_rect(r, t.round(10), t.raised);
        if picked {
            cx.canvas.stroke_round_rect(r, t.round(10), 2, t.accent);
        } else {
            cx.canvas.stroke_round_rect(r, t.round(10), 1, t.outline);
        }
        let ink = if picked { t.accent } else { t.text_dim };
        let (icon, rest) = r.inset_xy(14, 0).take_left(30);
        if card {
            source_icon(cx, icon, Source::Place(Place::Card), ink);
        } else {
            stick_icon(cx, icon, ink);
        }
        let (name_r, words_r) = rest.inset_xy(8, 0).take_left(150);
        cx.text(FontId::Bold, t.size_body, name_r, Align::Left, t.text, name);
        cx.text(
            FontId::Sans,
            t.size_small,
            words_r.inset_xy(4, 0),
            Align::Right,
            t.text_dim,
            &words,
        );
    }
    cx.text(
        FontId::Sans,
        t.size_small,
        d.note,
        Align::Left,
        t.text_dim,
        "The whole project goes to the drive you pick: its sounds and its takes too, so that drive alone can open it.",
    );
}

/// A USB stick: its body and, on top, its plug with two contacts.
fn stick_icon(cx: &mut PaintCx, r: Rect, c: Color) {
    let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
    cx.canvas
        .stroke_round_rect(Rect::new(x - 7, y - 3, 14, 15), 3, 2, c);
    cx.canvas
        .stroke_round_rect(Rect::new(x - 5, y - 11, 10, 9), 1, 2, c);
    cx.canvas.fill_rect(Rect::new(x - 3, y - 8, 2, 2), c);
    cx.canvas.fill_rect(Rect::new(x + 1, y - 8, 2, 2), c);
}

fn key_label(k: Key, shift: bool) -> String {
    match k {
        Key::Char(c) => {
            if shift {
                c.to_ascii_uppercase().to_string()
            } else {
                c.to_string()
            }
        }
        Key::Space => "space".into(),
        Key::Backspace => "Del".into(),
        Key::Shift => "Shift".into(),
        Key::Cancel => "Cancel".into(),
        Key::Done => "Done".into(),
    }
}

struct Ask {
    card: Rect,
    text: Rect,
    /// Where [`confirm_body`]'s lines go (empty when it has none).
    body: Rect,
    /// [`confirm_note`]'s box, under the body, when it has one.
    note: Option<Rect>,
    no: Rect,
    yes: Rect,
}

/// A box under a confirm sheet's lines: its heading (in the warning
/// colour) and its words. Screen 4b's takes still on the card.
fn confirm_note(what: &crate::state::Confirm) -> Option<(String, String)> {
    match what {
        crate::state::Confirm::SaveCardOut(a) if a.on_card > 0 => Some((
            match a.on_card {
                1 => "A take is on the card".to_string(),
                n => format!("{n} takes are on the card"),
            },
            "On the stick they're silent until the same card is back and you save again: then they're copied in.".to_string(),
        )),
        _ => None,
    }
}

/// The lines a confirm sheet says under its question, each with whether
/// it is faint: Delete for good on the SD card says why it can't be put
/// back (the SD card plan's screen 3c).
fn confirm_body(what: &crate::state::Confirm) -> Vec<(String, bool)> {
    match what {
        crate::state::Confirm::DeleteForGood(loc) => vec![
            (
                "The SD card has no Trash, so it can't be put back.".into(),
                false,
            ),
            (
                format!(
                    "It goes from the card's {}. Copy it to the library first to keep a copy on the USB stick.",
                    loc.parent().map(|p| p.names().join(" / ")).unwrap_or_default()
                ),
                true,
            ),
        ],
        // Screen 5b: why, and that nothing went. The stick's copy of a
        // card project's last good save (B3c) is said as such.
        crate::state::Confirm::OpenedEarlier(a) => {
            let last = match &a.last {
                Some(t) => format!("Its last save, {t}, doesn't check"),
                None => "Its last save doesn't check".to_string(),
            };
            let (opened, after) = if a.from_stick {
                (
                    format!("its copy on the USB stick, from {}", a.saved),
                    "Nothing was deleted: Earlier saves has the last save. Your next save puts this one back on the card.",
                )
            } else {
                (
                    format!("its save from {}", a.saved),
                    "Nothing was deleted: Earlier saves has both. Your next save carries on from this one.",
                )
            };
            vec![
                (
                    format!(
                        "{last}: it may have been cut off when the card came out or the power went. So {opened} opened instead."
                    ),
                    false,
                ),
                (after.to_string(), true),
            ]
        }
        // Screen 8b: what Check card found, line by line.
        crate::state::Confirm::CardChecked(k) => {
            let mut v = vec![(
                if k.problems {
                    "Its folders and files: the check found problems a repair would mend."
                        .to_string()
                } else {
                    match k.files {
                        Some(n) => format!(
                            "Its folders and files: no problems found ({} files).",
                            thousands(n)
                        ),
                        None => "Its folders and files: no problems found.".to_string(),
                    }
                },
                false,
            )];
            if k.marked {
                v.push((
                    "Its \u{201c}not put away cleanly\u{201d} mark is still set. Akai's system leaves it whenever it has had the card, so this is usual.".into(),
                    false,
                ));
            }
            if k.diskerror {
                v.push((
                    "It says a disk error was seen by the last system that wrote to it.".into(),
                    false,
                ));
            }
            v.push((
                if k.problems {
                    "Repair mends them and clears the mark, and then MPFree records and saves on the card again. Not now keeps it read only."
                } else {
                    "Repair clears the mark, and then MPFree records and saves on the card again. Not now keeps it read only."
                }
                .into(),
                true,
            ));
            v
        }
        // Screen 8c: what a repair can do, before it is chosen.
        crate::state::Confirm::RepairCard(_) => vec![
            (
                "Repair uses the MPC's own card repair. It rewrites the card's records to match what is really on it, and clears the mark.".into(),
                false,
            ),
            (
                "It can change files anywhere on the card, not only in MPFree's folder: a file whose record is wrong may come out shorter, or be moved to a folder of found pieces. If anything on the card matters to you, copy it to a computer first.".into(),
                false,
            ),
            (
                "It takes a minute or two. Leave the card in and the MPC on until it says it's done; then the card is checked again.".into(),
                true,
            ),
        ],
        crate::state::Confirm::SaveCardOut(a) => vec![(
            if a.read_only {
                "MPFree can save there again once the card is checked. Or save it whole on the USB stick: the card's copy stays as it was."
            } else if a.on_card > 0 {
                "Put the same card back in to save it there. Or save it on the USB stick: the card's copy stays as it was."
            } else {
                "Put the same card back in to save it there. Or save it whole on the USB stick: the card's copy stays as it was."
            }
            .to_string(),
            false,
        )],
        _ => Vec::new(),
    }
}

/// 4490 as "4,490".
fn thousands(n: u64) -> String {
    let d = n.to_string();
    let mut out = String::new();
    for (k, c) in d.chars().enumerate() {
        if k > 0 && (d.len() - k).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn confirm_geo(r: Rect, what: &crate::state::Confirm) -> Ask {
    let tall = !confirm_body(what).is_empty();
    let note = confirm_note(what).is_some();
    let (w, h) = match what {
        // Screen 4b: wider, and taller with the takes' box.
        crate::state::Confirm::SaveCardOut(_) => (820, if note { 372 } else { 268 }),
        // Screen 5b: its two paragraphs.
        crate::state::Confirm::OpenedEarlier(_) => (760, 320),
        // Screens 8b and 8c, as wide as 4b, with their paragraphs.
        crate::state::Confirm::CardChecked(k) => {
            (820, if k.marked && k.diskerror { 400 } else { 360 })
        }
        crate::state::Confirm::RepairCard(_) => (820, 420),
        _ if tall => (760, 300),
        _ => (620, 230),
    };
    let w = w.min(r.w - 40);
    let card = Rect::new(r.x + (r.w - w) / 2, r.y + (r.h - h) / 2, w, h);
    let inner = card.inset(24);
    let (btns, text) = inner.take_bottom(64);
    let (text, body) = if tall {
        let (t, rest) = text.take_top(48);
        (t, rest.take_bottom(16).1)
    } else {
        (text, Rect::new(text.x, text.bottom(), text.w, 0))
    };
    let (body, note) = if note {
        // The box at the body's foot, 94 high, under the lines.
        let (n, b) = body.take_bottom(96);
        (b, Some(n.take_bottom(94).0))
    } else {
        (body, None)
    };
    let bw = (btns.w - 12) / 2;
    Ask {
        card,
        text,
        body,
        note,
        no: Rect::new(btns.x, btns.y, bw, btns.h),
        yes: Rect::new(btns.x + bw + 12, btns.y, bw, btns.h),
    }
}

/// The Export panel's card and its touch areas (each used in the phases
/// that show it).
struct ExportGeo {
    card: Rect,
    title: Rect,
    make_label: Rect,
    mixdown: Rect,
    stems: Rect,
    midi: Rect,
    by_label: Rect,
    by_track: Rect,
    by_channel: Rect,
    by_words: Rect,
    range_label: Rect,
    arrangement: Rect,
    bars: Rect,
    fewer: Rect,
    count: Rect,
    more: Rect,
    range_words: Rect,
    file_label: Rect,
    /// 24-bit, 16-bit, 32-bit float, then 44.1 and 48 kHz.
    bits: [Rect; 3],
    rates: [Rect; 2],
    plays_label: Rect,
    plays: Rect,
    into_label: Rect,
    into: Rect,
    /// Running: the time done, and the bar under it.
    words: Rect,
    bar: Rect,
    /// Over: the outcome's lines.
    outcome: Rect,
    /// The bottom row: Close / Cancel on the left, Start / Show on the right.
    left: Rect,
    right: Rect,
}

fn export_geo(r: Rect) -> ExportGeo {
    let w = 780.min(r.w - 40);
    let h = 550.min(r.h - 24);
    let card = Rect::new(r.x + (r.w - w) / 2, r.y + (r.h - h) / 2, w, h);
    let inner = card.inset(24);
    let (title, rest) = inner.take_top(40);
    let (_, rest) = rest.take_top(10);
    let (bottom, body) = rest.take_bottom(BUTTON_H + 4);
    let bottom = bottom.take_bottom(BUTTON_H).0;
    let label_w = 120;
    let (make, rest) = body.take_top(BUTTON_H);
    let (make_label, make) = make.take_left(label_w);
    let tw = (make.w - 16) / 3;
    let mixdown = Rect::new(make.x, make.y, tw, make.h);
    let stems = Rect::new(make.x + tw + 8, make.y, tw, make.h);
    let midi = Rect::new(make.x + 2 * (tw + 8), make.y, make.w - 2 * (tw + 8), make.h);
    let (_, rest) = rest.take_top(8);
    let (by, rest) = rest.take_top(BUTTON_H);
    let (by_label, by) = by.take_left(label_w);
    let (by_track, by) = by.take_left(140);
    let (_, by) = by.take_left(8);
    let (by_channel, by) = by.take_left(140);
    let (_, by_words) = by.take_left(16);
    let (_, rest) = rest.take_top(14);
    let (range, rest) = rest.take_top(BUTTON_H);
    let (range_label, range) = range.take_left(label_w);
    let (arrangement, range) = range.take_left(200);
    let (_, range) = range.take_left(8);
    let (bars, range) = range.take_left(110);
    let (_, range) = range.take_left(16);
    let (fewer, range) = range.take_left(BUTTON_H + 8);
    let (count, range) = range.take_left(80);
    let (more, _) = range.take_left(BUTTON_H + 8);
    let (range_words, rest) = rest.take_top(34);
    let range_words = range_words.take_right(range_words.w - label_w).0;
    let (file, rest) = rest.take_top(BUTTON_H);
    let (file_label, file) = file.take_left(label_w);
    let (b24, file) = file.take_left(110);
    let (_, file) = file.take_left(8);
    let (b16, file) = file.take_left(110);
    let (_, file) = file.take_left(8);
    let (f32r, file) = file.take_left(150);
    let (_, file) = file.take_left(24);
    let (r44, file) = file.take_left(104);
    let (_, file) = file.take_left(8);
    let (r48, _) = file.take_left(104);
    let (_, rest) = rest.take_top(14);
    let (plays, rest) = rest.take_top(52);
    let (plays_label, plays) = plays.take_left(label_w);
    // The label beside the first line.
    let plays_label = plays_label.take_top(24).0;
    let (_, rest) = rest.take_top(8);
    let (into, _) = rest.take_top(30);
    let (into_label, into) = into.take_left(label_w);
    let (words, rest) = body.inset_xy(0, 20).take_top(56);
    let (_, rest) = rest.take_top(12);
    let (bar, _) = rest.take_top(18);
    let outcome = body.inset_xy(0, 12);
    let (left, rest) = bottom.take_left(220);
    let (right, _) = rest.take_right(260);
    ExportGeo {
        card,
        title,
        make_label,
        mixdown,
        stems,
        midi,
        by_label,
        by_track,
        by_channel,
        by_words,
        range_label,
        arrangement,
        bars,
        fewer,
        count,
        more,
        range_words,
        file_label,
        bits: [b24, b16, f32r],
        rates: [r44, r48],
        plays_label,
        plays,
        into_label,
        into,
        words,
        bar,
        outcome,
        left,
        right,
    }
}

/// What a touch on the Export panel at (x, y) means.
/// The panel's controls as they stand: where, what a tap means, and the
/// label (for the hit test and the page's targets).
fn export_controls(p: &ExportPanel, r: Rect) -> Vec<(Rect, ExportInput, &'static str)> {
    let g = export_geo(r);
    match p.phase {
        ExportPhase::Ready => vec![
            (g.mixdown, ExportInput::Mixdown, "Mixdown"),
            (g.stems, ExportInput::Stems, "Stems"),
            (g.midi, ExportInput::Midi, "MIDI file"),
            (g.by_track, ExportInput::ByTrack, "Track"),
            (g.by_channel, ExportInput::ByChannel, "Channel"),
            (g.arrangement, ExportInput::Arrangement, "Arrangement"),
            (g.bars, ExportInput::Bars, "Bars"),
            (g.fewer, ExportInput::Fewer, "-"),
            (g.more, ExportInput::More, "+"),
            (g.bits[0], ExportInput::Bits24, "24-bit"),
            (g.bits[1], ExportInput::Bits16, "16-bit"),
            (g.bits[2], ExportInput::Float32, "32-bit float"),
            (g.rates[0], ExportInput::Rate44, "44.1 kHz"),
            (g.rates[1], ExportInput::Rate48, "48 kHz"),
            (g.left, ExportInput::Close, "Close"),
            (g.right, ExportInput::Start, "Start"),
        ],
        ExportPhase::Running { .. } => vec![(g.right, ExportInput::Cancel, "Cancel")],
        ExportPhase::Done {
            folder: Some(_), ..
        } => vec![
            (g.left, ExportInput::Close, "Close"),
            (g.right, ExportInput::Show, "Show in BROWSE"),
        ],
        ExportPhase::Done { .. } | ExportPhase::Stopped(_) => {
            vec![(g.left, ExportInput::Close, "Close")]
        }
    }
}

fn export_hit(p: &ExportPanel, r: Rect, x: i32, y: i32) -> Option<ExportInput> {
    export_controls(p, r)
        .into_iter()
        .find(|(rr, _, _)| rr.contains(x, y))
        .map(|(_, i, _)| i)
}

/// `text` in lines no wider than `w` (a word wider than `w` gets a line of
/// its own).
fn wrap(cx: &mut PaintCx, font: FontId, size: f32, text: &str, w: i32) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for word in text.split(' ') {
        match lines.last_mut() {
            Some(l) if cx.measure(font, size, &format!("{l} {word}")) <= w => {
                l.push(' ');
                l.push_str(word);
            }
            _ => lines.push(word.to_string()),
        }
    }
    lines
}

/// Draws `text` wrapped into `r`, from its top, `line` pixels a line;
/// lines past its bottom are left out.
fn paint_lines(
    cx: &mut PaintCx,
    r: Rect,
    font: FontId,
    size: f32,
    line: i32,
    ink: Color,
    text: &str,
) {
    let lines = wrap(cx, font, size, text, r.w);
    for (k, l) in lines.iter().enumerate() {
        let lr = Rect::new(r.x, r.y + k as i32 * line, r.w, line);
        if lr.bottom() > r.bottom() + 1 {
            break;
        }
        cx.text(font, size, lr, Align::Left, ink, l);
    }
}

fn paint_export(cx: &mut PaintCx, r: Rect, p: &ExportPanel) {
    let t = cx.theme.clone();
    cx.canvas.fill_rect(r, t.bg.with_alpha(200));
    let g = export_geo(r);
    cx.canvas.fill_round_rect(g.card, t.radius, t.surface);
    cx.canvas.stroke_round_rect(g.card, t.radius, 1, t.outline);
    let title = match &p.phase {
        ExportPhase::Ready => "Export",
        ExportPhase::Running { .. } => "Exporting",
        ExportPhase::Done { .. } => "Exported",
        ExportPhase::Stopped(_) => "Export stopped",
    };
    cx.text(
        FontId::Bold,
        t.size_title + 3.0,
        g.title,
        Align::Left,
        t.text,
        title,
    );
    let label = |cx: &mut PaintCx, rr: Rect, s: &str| {
        cx.text(FontId::Bold, t.size_body, rr, Align::Left, t.text_dim, s);
    };
    match &p.phase {
        ExportPhase::Ready => {
            label(cx, g.make_label, "Make");
            button(cx, g.mixdown, "Mixdown", p.mixdown, false);
            let stems = format!("Stems ({})", p.stem_count().0);
            button(cx, g.stems, &stems, p.stems, false);
            button(cx, g.midi, "MIDI file", p.midi, false);
            label(cx, g.by_label, "Stems by");
            button(cx, g.by_track, "Track", p.by == StemsBy::Track, false);
            button(cx, g.by_channel, "Channel", p.by == StemsBy::Channel, false);
            paint_lines(
                cx,
                g.by_words.inset_xy(0, 4),
                FontId::Sans,
                t.size_small,
                24,
                if p.stems { t.text_dim } else { t.text_faint },
                &p.by_words(),
            );
            label(cx, g.range_label, "Range");
            if p.setup.arrangement.is_some() {
                button(
                    cx,
                    g.arrangement,
                    "Arrangement",
                    p.range == ExportRange::Arrangement,
                    false,
                );
            } else {
                cx.canvas
                    .stroke_round_rect(g.arrangement, t.round(10), 1, t.outline);
                cx.text(
                    FontId::Sans,
                    t.size_small,
                    g.arrangement,
                    Align::Center,
                    t.text_faint,
                    "No arrangement",
                );
            }
            let on_bars = matches!(p.range, ExportRange::Bars(_));
            button(cx, g.bars, "Bars", on_bars, false);
            button(cx, g.fewer, "-", false, false);
            cx.text(
                FontId::Bold,
                t.size_title,
                g.count,
                Align::Center,
                if on_bars { t.text } else { t.text_dim },
                &p.bars.to_string(),
            );
            button(cx, g.more, "+", false, false);
            cx.text(
                FontId::Sans,
                t.size_small,
                g.range_words,
                Align::Left,
                t.text_dim,
                &p.range_words(),
            );
            label(cx, g.file_label, "File");
            let bits = [
                (ExportBits::I24, "24-bit"),
                (ExportBits::I16, "16-bit"),
                (ExportBits::F32, "32-bit float"),
            ];
            for (rr, (b, name)) in g.bits.iter().zip(bits) {
                button(cx, *rr, name, p.format.bits == b, false);
            }
            let rates = EXPORT_RATES.iter().zip(["44.1 kHz", "48 kHz"]);
            for (rr, (rate, name)) in g.rates.iter().zip(rates) {
                button(cx, *rr, name, p.format.rate == *rate, false);
            }
            label(cx, g.plays_label, "Plays");
            paint_lines(
                cx,
                g.plays,
                FontId::Sans,
                t.size_small,
                24,
                t.text,
                &p.setup.mode,
            );
            label(cx, g.into_label, "Into");
            cx.text(
                FontId::Sans,
                t.size_small,
                g.into,
                Align::Left,
                t.text,
                &p.setup.folder,
            );
            button(cx, g.left, "Close", false, false);
            if p.can_start() {
                button(cx, g.right, "Start", true, false);
            } else {
                cx.canvas
                    .stroke_round_rect(g.right, t.round(10), 1, t.outline);
                cx.text(
                    FontId::Sans,
                    t.size_small,
                    g.right,
                    Align::Center,
                    t.text_faint,
                    "Tick something to make",
                );
            }
        }
        ExportPhase::Running { words, part } => {
            cx.text(
                FontId::Bold,
                t.size_title + 9.0,
                g.words,
                Align::Center,
                t.text,
                words,
            );
            cx.canvas.fill_round_rect(g.bar, g.bar.h / 2, t.raised);
            if let Some(f) = part {
                let w = ((g.bar.w as f32) * f).round() as i32;
                if w > 0 {
                    cx.canvas.fill_round_rect(
                        Rect::new(g.bar.x, g.bar.y, w.max(g.bar.h), g.bar.h),
                        g.bar.h / 2,
                        t.accent,
                    );
                }
            }
            label(cx, g.plays_label, "Plays");
            paint_lines(
                cx,
                g.plays,
                FontId::Sans,
                t.size_small,
                24,
                t.text,
                &p.setup.mode,
            );
            label(cx, g.into_label, "Into");
            cx.text(
                FontId::Sans,
                t.size_small,
                g.into,
                Align::Left,
                t.text,
                &p.setup.folder,
            );
            button(cx, g.right, "Cancel", false, true);
        }
        ExportPhase::Done { text, folder } => {
            paint_lines(cx, g.outcome, FontId::Sans, t.size_body, 30, t.text, text);
            button(cx, g.left, "Close", false, false);
            if folder.is_some() {
                button(cx, g.right, "Show in BROWSE", true, false);
            }
        }
        ExportPhase::Stopped(text) => {
            paint_lines(cx, g.outcome, FontId::Sans, t.size_body, 30, t.bad, text);
            button(cx, g.left, "Close", false, false);
        }
    }
}

/// The widget.
pub struct BrowserView {
    screen: Screen,
    inputs: Vec<Input>,
    /// A finger on the list: (finger, start y, rows scrolled so far, dragging).
    drag: Option<(u64, i32, i32, bool)>,
    /// The last rect drawn in, for the rows that fit.
    visible: usize,
    /// A finger on the pad map, which lets go of its pad when it lifts.
    map_finger: Option<u64>,
}

impl BrowserView {
    pub fn new(screen: Screen) -> BrowserView {
        BrowserView {
            screen,
            inputs: Vec::new(),
            drag: None,
            visible: 11,
            map_finger: None,
        }
    }

    /// Where the Selected panel is in a browser drawn in `r`: the app's
    /// Make a phrase sheet goes over it (step 3 of the phrases).
    pub fn detail_rect(&self, r: Rect) -> Rect {
        Geo::new(r, &self.screen).detail
    }

    /// The middle of pad `pad` (0 to 15) of the pad map, in a browser
    /// drawn in `r` showing `screen` (for tests and the touch tools).
    pub fn map_point(r: Rect, screen: &Screen, pad: usize) -> Option<(i32, i32)> {
        let c = *Geo::new(r, screen).map?.cells.get(pad)?;
        Some((c.x + c.w / 2, c.y + c.h / 2))
    }

    /// The pad map's pad under (x, y), while nothing is over the browser.
    fn map_hit(&self, r: Rect, x: i32, y: i32) -> Option<usize> {
        let s = &self.screen;
        if !matches!(s.modal, Modal::None)
            || s.export.is_some()
            || s.plugins.is_some()
            || s.sets.is_some()
        {
            return None;
        }
        Geo::new(r, s)
            .map?
            .cells
            .iter()
            .position(|c| c.contains(x, y))
    }

    pub fn show(&mut self, screen: Screen) {
        self.screen = screen;
    }

    pub fn screen(&self) -> &Screen {
        &self.screen
    }

    pub fn take_inputs(&mut self) -> Vec<Input> {
        std::mem::take(&mut self.inputs)
    }

    /// How many rows the list had room for when last drawn or touched.
    pub fn visible_rows(&self) -> usize {
        self.visible
    }

    /// The rows that fit in a browser drawn in `r`.
    pub fn rows_in(r: Rect) -> usize {
        Geo::new(r, &Screen::empty()).visible()
    }

    /// As [`BrowserView::rows_in`], with the list's foot note shown
    /// (`Screen::list_note`) when `note` is true.
    pub fn rows_in_noted(r: Rect, note: bool) -> usize {
        let mut s = Screen::empty();
        if note {
            s.list_note = Some(String::new());
        }
        Geo::new(r, &s).visible()
    }

    /// The middle of the star of the `k`th row shown, in a browser drawn
    /// in `r` (for tests and the touch tools).
    pub fn star_point(r: Rect, k: usize) -> (i32, i32) {
        let sr = star_rect(Geo::new(r, &Screen::empty()).row_rect(k));
        (sr.x + sr.w / 2, sr.y + sr.h / 2)
    }

    /// The middle of New project at the foot of the places column, in a
    /// browser drawn in `r` showing `s` (None: it isn't shown).
    pub fn new_project_point(r: Rect, s: &Screen) -> Option<(i32, i32)> {
        Geo::new(r, s)
            .new_project
            .map(|b| (b.x + b.w / 2, b.y + b.h / 2))
    }

    /// The middle of the places column's row for `SOURCES[i]`, in a
    /// browser drawn in `r` showing `s` (None: that place isn't shown).
    pub fn place_point(r: Rect, s: &Screen, i: usize) -> Option<(i32, i32)> {
        let k = s.sources.iter().position(|&x| x == i)?;
        let p = *Geo::new(r, s).place_rows.get(k)?;
        Some((p.x + p.w / 2, p.y + p.h / 2))
    }

    /// The rows that fit in the Plugins place's list in a browser drawn
    /// in `r`.
    pub fn plugin_rows_in(r: Rect) -> usize {
        crate::plugins::rows_in(Geo::new(r, &Screen::empty()).list)
    }

    /// The rows that fit in the Sets place's list in a browser drawn in
    /// `r`: sets or projects, and a set's songs.
    pub fn set_rows_in(r: Rect) -> (usize, usize) {
        let list = Geo::new(r, &Screen::empty()).list;
        (
            crate::sets::rows_in(list, crate::sets::SetsView::List),
            crate::sets::rows_in(list, crate::sets::SetsView::Edit),
        )
    }

    fn hit(&self, r: Rect, x: i32, y: i32) -> Option<Input> {
        let s = &self.screen;
        if let Some(p) = &s.export {
            return export_hit(p, r, x, y).map(Input::Export);
        }
        match &s.modal {
            Modal::Keyboard { .. } => {
                let k = keyboard_geo(r, save_to_of(&s.modal).is_some());
                if let Some(d) = &k.drives {
                    if d.card.contains(x, y) {
                        return Some(Input::SaveTo(true));
                    }
                    if d.stick.contains(x, y) {
                        return Some(Input::SaveTo(false));
                    }
                }
                return k
                    .keys
                    .iter()
                    .find(|(_, kr)| kr.contains(x, y))
                    .map(|(key, _)| Input::Key(*key));
            }
            Modal::Confirm { what, .. } => {
                let a = confirm_geo(r, what);
                if a.yes.contains(x, y) {
                    return Some(Input::ConfirmYes);
                }
                if a.no.contains(x, y) {
                    return Some(Input::ConfirmNo);
                }
                // Screen 5b's sheet only tells: a tap beside it closes it,
                // as OK does (its left-hand button opens Earlier saves).
                if !a.card.contains(x, y) {
                    return Some(match what {
                        crate::state::Confirm::OpenedEarlier(_) => Input::ConfirmYes,
                        _ => Input::ConfirmNo,
                    });
                }
                return None;
            }
            Modal::None => {}
        }
        let g = Geo::new(r, s);
        if let Some(k) = g.place_rows.iter().position(|pr| pr.contains(x, y)) {
            return Some(Input::Source(s.sources[k]));
        }
        if g.new_project.is_some_and(|b| b.contains(x, y)) {
            return Some(Input::Button(Button::NewProject));
        }
        if let Some(p) = &s.plugins {
            return crate::plugins::hit(g.list, g.detail, p, x, y).map(Input::Plugins);
        }
        if let Some(p) = &s.sets {
            return crate::sets::hit(g.list, g.detail, p, x, y).map(Input::Sets);
        }
        if s.can_go_back && g.back.contains(x, y) {
            return Some(Input::Back);
        }
        if g.ejected.as_ref().is_some_and(|e| e.again.contains(x, y)) {
            return Some(Input::Button(Button::UseCardAgain));
        }
        if let Some((b, _)) = g.list_buttons.iter().find(|(_, br)| br.contains(x, y)) {
            return Some(Input::Button(*b));
        }
        if let Some((f, _)) = g.filters.iter().find(|(_, fr)| fr.contains(x, y)) {
            return Some(Input::Filter(*f));
        }
        if g.search.contains(x, y) {
            return Some(Input::Search);
        }
        if g.sort.contains(x, y) {
            return Some(Input::Sort);
        }
        if let Some((b, _)) = g.detail_buttons.iter().find(|(_, br)| br.contains(x, y)) {
            return Some(Input::Button(*b));
        }
        if let (Some(m), Some(map)) = (&g.map, &s.pad_map) {
            if map.banks > 1 && m.prev.contains(x, y) {
                return Some(Input::MapBank(-1));
            }
            if map.banks > 1 && m.next.contains(x, y) {
                return Some(Input::MapBank(1));
            }
        }
        if g.rows.contains(x, y) {
            let k = ((y - g.rows.y) / ROW_H) as usize;
            let i = s.top + k;
            if k < g.visible() && i < s.rows.len() {
                if starrable(&s.rows[i]) && star_rect(g.row_rect(k)).contains(x, y) {
                    return Some(Input::Star(i));
                }
                return Some(Input::Row(i));
            }
        }
        None
    }
}

impl Widget for BrowserView {
    fn paint(&self, cx: &mut PaintCx, r: Rect) {
        let s = &self.screen;
        let g = Geo::new(r, s);
        let t = cx.theme.clone();
        // Places.
        draw::card_sized(cx, g.places, &s.title, "");
        for (&i, pr) in s.sources.iter().zip(&g.place_rows) {
            let src = &SOURCES[i];
            let on = i == s.source;
            if on {
                cx.canvas.fill_round_rect(*pr, t.round(10), t.raised);
                cx.canvas
                    .fill_round_rect(Rect::new(pr.x, pr.y + 12, 4, pr.h - 24), 2, t.accent);
            }
            let (icon, text) = pr.inset_xy(12, 0).take_left(30);
            source_icon(cx, icon, *src, if on { t.accent } else { t.text_dim });
            let face = if on { FontId::Bold } else { FontId::Sans };
            let label = s.place_label(i);
            let px = cx.fit_size(face, TextRole::Label, t.size_body, label, text.w - 16);
            cx.text(
                face,
                px,
                text.inset_xy(8, 0),
                Align::Left,
                if on { t.text } else { t.text_dim },
                label,
            );
            if s.card_ejected && *src == Source::Place(Place::Card) {
                cx.text(
                    FontId::Sans,
                    t.sized(TextRole::Annotation, t.size_small),
                    text.inset_xy(8, 0),
                    Align::Right,
                    t.text_dim,
                    "out",
                );
            }
        }
        if let Some(b) = g.new_project {
            button(cx, b, Button::NewProject.label(), false, false);
        }
        if let Some(p) = &s.plugins {
            crate::plugins::paint(cx, g.list, g.detail, p);
        } else if let Some(p) = &s.sets {
            crate::sets::paint(cx, g.list, g.detail, p);
        } else {
            paint_files(cx, &g, s);
        }
        paint_over(cx, r, s);
    }

    fn targets(&self, r: Rect) -> Vec<Target> {
        let s = &self.screen;
        if let Some(p) = &s.export {
            // The panel takes the screen: only its controls.
            return export_controls(p, r)
                .into_iter()
                .map(|(rr, i, label)| Target::tap("export", i as usize, label, rr))
                .collect();
        }
        match &s.modal {
            Modal::Keyboard { .. } => {
                let k = keyboard_geo(r, save_to_of(&s.modal).is_some());
                // The drive picked has nothing more to do (as a switch's
                // side that is on).
                let card = save_to_of(&s.modal).is_some_and(|t| t.card);
                let mut out: Vec<Target> = k
                    .drives
                    .iter()
                    .flat_map(|d| {
                        [
                            Target::tap("save-to", 0, "SD card", d.card).disabled_if(card),
                            Target::tap("save-to", 1, "USB stick", d.stick).disabled_if(!card),
                        ]
                    })
                    .collect();
                out.extend(
                    k.keys
                        .iter()
                        .enumerate()
                        .map(|(i, (key, kr))| Target::tap("key", i, format!("{key:?}"), *kr)),
                );
                return out;
            }
            Modal::Confirm { what, .. } => {
                let a = confirm_geo(r, what);
                return vec![
                    Target::tap("confirm-yes", 0, "Yes", a.yes),
                    Target::tap("confirm-no", 0, "No", a.no),
                ];
            }
            Modal::None => {}
        }
        let g = Geo::new(r, s);
        let mut out = Vec::new();
        for (k, pr) in g.place_rows.iter().enumerate() {
            let label = s.sources.get(k).map_or("", |&i| s.place_label(i));
            out.push(Target::tap("place", k, label, *pr));
        }
        if let Some(b) = g.new_project {
            let n = Button::NewProject;
            out.push(Target::tap("button", n as usize, n.label(), b));
        }
        if let Some(e) = &g.ejected {
            let n = Button::UseCardAgain;
            out.push(Target::tap("button", n as usize, n.label(), e.again));
        }
        if let Some(p) = &s.plugins {
            out.extend(crate::plugins::targets(g.list, g.detail, p));
            return out;
        }
        if let Some(p) = &s.sets {
            out.extend(crate::sets::targets(g.list, g.detail, p));
            return out;
        }
        if s.can_go_back {
            out.push(Target::tap("back", 0, "‹ Back", g.back));
        }
        for (b, br) in &g.list_buttons {
            out.push(Target::tap("button", *b as usize, b.label(), *br));
        }
        for (b, br) in &g.detail_buttons {
            let label = detail_label(s, *b);
            out.push(
                Target::tap("button", *b as usize, &label, *br)
                    .disabled_if(s.detail.off.contains(b)),
            );
        }
        if let (Some(m), Some(map)) = (&g.map, &s.pad_map) {
            if map.banks > 1 {
                out.push(Target::tap("pad-map-bank", 0, "‹ Bank", m.prev));
                out.push(Target::tap("pad-map-bank", 1, "Bank ›", m.next));
            }
            for (i, (cell, cr)) in map.cells.iter().zip(&m.cells).enumerate() {
                let label = match &cell.name {
                    Some(n) => format!("{} {n}", cell.label),
                    None => format!("{} empty", cell.label),
                };
                out.push(Target::tap("pad-map", i, label, *cr));
            }
        }
        // The filter showing is drawn lit: a tap on it changes nothing.
        for (f, fr) in &g.filters {
            out.push(
                Target::tap("filter", *f as usize, f.label(), *fr).disabled_if(*f == s.filter),
            );
        }
        out.push(Target::tap("search", 0, "Search", g.search));
        out.push(Target::tap("sort", 0, "Sort", g.sort));
        let shown = g.visible().min(s.rows.len().saturating_sub(s.top));
        for k in 0..shown {
            let rr = Rect::new(g.rows.x, g.rows.y + k as i32 * ROW_H, g.rows.w, ROW_H);
            let row = &s.rows[s.top + k];
            if starrable(row) {
                let star = star_rect(g.row_rect(k));
                out.push(Target::tap(
                    "star",
                    s.top + k,
                    format!("Star {}", row.name),
                    star,
                ));
            }
            out.push(Target::tap("row", s.top + k, row.name.clone(), rr));
        }
        out
    }

    fn touch(&mut self, finger: u64, phase: Touch, x: i32, y: i32, r: Rect) -> Option<EventKind> {
        let g = Geo::new(r, &self.screen);
        self.visible = g.visible();
        let rows = match (&self.screen.plugins, &self.screen.sets) {
            (Some(p), _) => crate::plugins::rows_rect(g.list, g.detail, p),
            (None, Some(p)) => crate::sets::rows_rect(g.list, g.detail, p),
            (None, None) => g.rows,
        };
        let on_list = matches!(self.screen.modal, Modal::None)
            && self.screen.export.is_none()
            && rows.contains(x, y);
        // The pad map's pads are pads: one sounds while a finger holds it.
        if phase == Touch::Down {
            if let Some(pad) = self.map_hit(r, x, y) {
                self.map_finger = Some(finger);
                self.inputs.push(Input::MapPad { pad, down: true });
                return Some(EventKind::Value(0.0));
            }
        }
        if matches!(phase, Touch::Up | Touch::Cancel) && self.map_finger == Some(finger) {
            self.map_finger = None;
            self.inputs.push(Input::MapPad {
                pad: 0,
                down: false,
            });
            return Some(EventKind::Value(0.0));
        }
        match phase {
            Touch::Down => {
                self.drag = Some((finger, y, 0, false));
                if !on_list {
                    // Buttons act on lift; nothing yet.
                }
                None
            }
            Touch::Move => {
                let (f, y0, done, dragging) = self.drag?;
                if f != finger {
                    return None;
                }
                let dy = y0 - y;
                if !dragging && dy.abs() < drag() {
                    return None;
                }
                let want = dy / ROW_H;
                self.drag = Some((f, y0, want, true));
                if want != done {
                    self.inputs.push(if self.screen.plugins.is_some() {
                        Input::Plugins(crate::plugins::PluginInput::Scroll(want - done))
                    } else if self.screen.sets.is_some() {
                        Input::Sets(crate::sets::SetInput::Scroll(want - done))
                    } else {
                        Input::Scroll(want - done)
                    });
                    return Some(EventKind::Value(0.0));
                }
                None
            }
            Touch::Up => {
                let (f, _, _, dragging) = self.drag.take()?;
                if f != finger || dragging {
                    return None;
                }
                let i = self.hit(r, x, y)?;
                self.inputs.push(i);
                Some(EventKind::Value(0.0))
            }
            Touch::Cancel => {
                self.drag = None;
                None
            }
        }
    }
}

/// What a detail button says. For a sound, Load names the pad it goes on
/// (Load on A5) and Load to pad says when (Next pad hit); for a kit, Load
/// names the track it goes on (Load on Drums); Audition says whether it is
/// on.
fn detail_label(s: &Screen, b: Button) -> String {
    let row = s.selected.and_then(|i| s.rows.get(i));
    let sound = row.is_some_and(|r| matches!(r.kind, Kind::Audio(_)));
    let kit = row.is_some_and(|r| r.kind == Kind::Kit && r.factory.is_none());
    match b {
        Button::Load if kit => s
            .kit_on
            .as_ref()
            .map_or_else(|| b.label().into(), |track| format!("Load on {track}")),
        Button::Load if sound => s
            .load_on
            .as_ref()
            .map_or_else(|| b.label().into(), |pad| format!("Load on {pad}")),
        Button::LoadToPad if sound => "Next pad hit".into(),
        Button::Audition if s.audition => "Audition on".into(),
        Button::Audition => "Audition off".into(),
        _ => b.label().into(),
    }
}

fn button(cx: &mut PaintCx, r: Rect, label: &str, lit: bool, danger: bool) {
    let t = cx.theme.clone();
    let fill = if lit { t.picked() } else { t.raised };
    cx.canvas.fill_round_rect(r, t.round(10), fill);
    let ink = if lit {
        t.on_picked()
    } else if danger {
        t.bad
    } else {
        t.text
    };
    let px = cx.fit_size(FontId::Sans, TextRole::Label, t.size_body, label, r.w - 12);
    cx.text(FontId::Sans, px, r, Align::Center, ink, label);
}

/// A button that does nothing here: no fill, an outline and faint
/// words (a tap only says why).
fn off_button(cx: &mut PaintCx, r: Rect, label: &str) {
    let t = cx.theme.clone();
    cx.canvas.stroke_round_rect(r, t.round(10), 1, t.outline);
    let px = cx.fit_size(FontId::Sans, TextRole::Label, t.size_body, label, r.w - 12);
    cx.text(FontId::Sans, px, r, Align::Center, t.text_faint, label);
}

fn chip(cx: &mut PaintCx, r: Rect, label: &str, on: bool) {
    let t = cx.theme.clone();
    if on {
        cx.canvas.fill_round_rect(r, r.h / 2, t.picked());
    } else {
        cx.canvas.stroke_round_rect(r, r.h / 2, 1, t.outline);
    }
    let px = cx.fit_size(FontId::Sans, TextRole::Label, t.size_small, label, r.w - 12);
    cx.text(
        FontId::Sans,
        px,
        r,
        Align::Center,
        if on { t.on_picked() } else { t.text_dim },
        label,
    );
}

/// Width of the star at a row's right end.
const STAR_W: i32 = 44;

/// Whether a row has a star to tap (it points at something in the library).
fn starrable(row: &Row) -> bool {
    // What is on the SD card comes and goes with the card: never starred.
    row.loc.as_ref().is_some_and(|l| l.place != Place::Card)
        && row.trash_id.is_none()
        && row.version.is_none()
}

/// The tap target of a row's star (the row's right end).
fn star_rect(rr: Rect) -> Rect {
    Rect::new(rr.right() - STAR_W, rr.y, STAR_W, rr.h)
}

fn paint_row(cx: &mut PaintCx, rr: Rect, row: &Row, selected: bool) {
    let t = cx.theme.clone();
    if selected {
        cx.canvas.fill_round_rect(rr, t.round(10), t.raised);
        cx.canvas
            .fill_round_rect(Rect::new(rr.x, rr.y + 12, 4, rr.h - 24), 2, t.accent);
    }
    let inner = rr.inset_xy(14, 0);
    let (icon, rest) = inner.take_left(30);
    let colour = match row.kind {
        Kind::Audio(_) => draw::sound_color(&row.name).map_or(t.accent, |c| t.content(c)),
        Kind::Project => t.accent2,
        Kind::Folder => t.text_dim,
        Kind::Kit => t.good,
        Kind::Preset => t.accent2,
        _ => t.text_faint,
    };
    kind_icon(cx, icon, row.kind, colour);
    // The star: lit for a favourite, faint for the rest; a tap on it
    // toggles (Jay, 16 Nov: no Favourite button).
    let rest = if starrable(row) {
        let star = star_rect(rr);
        let (cx0, cy0) = (star.x + star.w / 2, star.y + star.h / 2);
        if row.favourite {
            star_shape(cx, cx0, cy0, 10, t.warn);
        } else {
            star_shape(
                cx,
                cx0,
                cy0,
                10,
                if selected { t.text_faint } else { t.outline },
            );
        }
        Rect::new(rest.x, rest.y, (star.x - rest.x).max(0), rest.h)
    } else {
        rest
    };
    let detail_px = t.sized(TextRole::Annotation, t.size_small);
    // A project on the SD card: its drive in the accent, the card's mark
    // before the words (the SD card plan's screen 5a).
    let on_card = row.kind == Kind::Project
        && row.detail == ON_CARD
        && row.loc.as_ref().is_some_and(|l| l.place == Place::Card);
    let mark_w = if on_card { CARD_MARK_W } else { 0 };
    let dw = if row.detail.is_empty() {
        0
    } else {
        (cx.measure(FontId::Sans, detail_px, &row.detail) + mark_w).min(rest.w / 2) + 16
    };
    let (detail, name) = rest.take_right(dw);
    let name = name.inset_xy(10, 0);
    let face = if selected { FontId::Bold } else { FontId::Sans };
    let name_px = cx.fit_size(face, TextRole::Name, t.size_body, &row.name, name.w);
    let fitted = cx.fonts.face(face).fit(name_px, &row.name, name.w);
    cx.text(face, name_px, name, Align::Left, t.text, &fitted);
    if dw > 0 {
        let ink = if on_card { t.accent } else { t.text_dim };
        let fitted = cx
            .fonts
            .face(FontId::Sans)
            .fit(detail_px, &row.detail, detail.w - mark_w);
        cx.text(FontId::Sans, detail_px, detail, Align::Right, ink, &fitted);
        if on_card {
            let words = cx.measure(FontId::Sans, detail_px, &fitted);
            let x = detail.right() - words - mark_w;
            card_mark(cx, Rect::new(x, detail.y, mark_w - 6, detail.h), ink);
        }
    }
}

/// Width of the SD card's mark before a row's drive words, with its gap.
const CARD_MARK_W: i32 = 18;

/// The SD card's mark at a row's size: its outline, the top right corner
/// cut and its contacts, as the SD card place's icon, smaller.
fn card_mark(cx: &mut PaintCx, r: Rect, c: Color) {
    let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
    // Left, bottom, right and top, the top stopping where the corner is
    // cut, and the cut in steps a pixel wide down to the right side.
    for e in [
        Rect::new(x - 6, y - 8, 2, 16),
        Rect::new(x - 6, y + 6, 12, 2),
        Rect::new(x + 4, y - 4, 2, 12),
        Rect::new(x - 6, y - 8, 8, 2),
    ] {
        cx.canvas.fill_rect(e, c);
    }
    for k in 0..4 {
        cx.canvas
            .fill_rect(Rect::new(x + 2 + k, y - 8 + k, 2, 2), c);
    }
    for k in 0..2 {
        cx.canvas
            .fill_rect(Rect::new(x - 3 + 3 * k, y - 5, 2, 4), c);
    }
}

fn paint_overview(cx: &mut PaintCx, r: Rect, o: &[(f32, f32)], c: Color) {
    let t = cx.theme.clone();
    cx.canvas
        .fill_round_rect(r, t.round(8), t.bg.with_alpha(160));
    if o.is_empty() || r.w <= 4 {
        return;
    }
    let mid = r.y + r.h / 2;
    let half = (r.h / 2 - 6) as f32;
    cx.canvas
        .fill_rect(Rect::new(r.x + 4, mid, r.w - 8, 1), t.outline);
    let w = r.w - 8;
    for x in 0..w {
        let i = (x as usize * o.len()) / w as usize;
        let (lo, hi) = o[i.min(o.len() - 1)];
        let y0 = mid - (hi * half) as i32;
        let y1 = mid - (lo * half) as i32;
        cx.canvas
            .fill_rect(Rect::new(r.x + 4 + x, y0, 1, (y1 - y0).max(1)), c);
    }
}

/// Small line icons, drawn so no picture files are needed.
fn kind_icon(cx: &mut PaintCx, r: Rect, k: Kind, c: Color) {
    let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
    match k {
        Kind::Folder => {
            cx.canvas
                .fill_round_rect(Rect::new(x - 12, y - 9, 10, 5), 2, c);
            cx.canvas
                .fill_round_rect(Rect::new(x - 12, y - 6, 24, 16), 3, c);
        }
        Kind::Project => {
            cx.canvas
                .stroke_round_rect(Rect::new(x - 8, y - 11, 20, 18), 3, 2, c.with_alpha(140));
            cx.canvas
                .fill_round_rect(Rect::new(x - 12, y - 7, 20, 18), 3, c);
        }
        Kind::Audio(f) => {
            let hs = [4, 9, 14, 7, 11, 5];
            for (i, h) in hs.iter().enumerate() {
                cx.canvas.fill_round_rect(
                    Rect::new(x - 12 + i as i32 * 4, y - h / 2 - 1, 3, *h + 2),
                    1,
                    c,
                );
            }
            if f == AudioFormat::Flac {
                cx.canvas.fill_rect(Rect::new(x + 12, y - 9, 2, 2), c);
            }
        }
        Kind::Kit => {
            for (dx, dy) in [(-11, -10), (1, -10), (-11, 1), (1, 1)] {
                cx.canvas
                    .fill_round_rect(Rect::new(x + dx, y + dy, 10, 9), 2, c);
            }
        }
        Kind::Preset => {
            // A knob: a ring with its pointer.
            cx.canvas
                .stroke_round_rect(Rect::new(x - 10, y - 10, 20, 20), 10, 2, c);
            cx.canvas.fill_rect(Rect::new(x - 1, y - 9, 2, 9), c);
        }
        Kind::Pattern => {
            for i in 0..4 {
                let h = if i % 2 == 0 { 8 } else { 14 };
                cx.canvas
                    .fill_rect(Rect::new(x - 11 + i * 6, y + 7 - h, 4, h), c);
            }
        }
        Kind::Midi => {
            // A 5-pin socket: a ring and its pins.
            cx.canvas
                .stroke_round_rect(Rect::new(x - 11, y - 11, 22, 22), 11, 2, c);
            for (dx, dy) in [(-6, -1), (-4, 4), (0, 6), (4, 4), (6, -1)] {
                cx.canvas
                    .fill_rect(Rect::new(x + dx - 1, y + dy - 1, 3, 3), c);
            }
        }
        Kind::Set => {
            // A list in order: three dots, three lines.
            for k in 0..3 {
                cx.canvas
                    .fill_round_rect(Rect::new(x - 11, y - 9 + k * 8, 4, 3), 1, c);
                cx.canvas
                    .fill_round_rect(Rect::new(x - 4, y - 9 + k * 8, 15, 3), 1, c);
            }
        }
        Kind::Other => {
            cx.canvas
                .stroke_round_rect(Rect::new(x - 8, y - 11, 16, 22), 2, 2, c);
        }
    }
}

fn source_icon(cx: &mut PaintCx, r: Rect, s: Source, c: Color) {
    match s {
        Source::Place(Place::Projects) => kind_icon(cx, r, Kind::Project, c),
        Source::Place(Place::Samples) => kind_icon(cx, r, Kind::Audio(AudioFormat::Wav), c),
        Source::Place(Place::Kits) | Source::Factory => kind_icon(cx, r, Kind::Kit, c),
        Source::Place(Place::Instruments) => kind_icon(cx, r, Kind::Preset, c),
        Source::Place(Place::Patterns) => kind_icon(cx, r, Kind::Pattern, c),
        Source::Place(Place::Recordings) => {
            draw::dot(cx, r.x + r.w / 2, r.y + r.h / 2, 8, c);
        }
        // A list: three lines (set lists, live shows B1).
        Source::Place(Place::Sets) => {
            let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
            for k in -1..=1 {
                cx.canvas
                    .fill_rect(Rect::new(x - 10, y + k * 7 - 1, 3, 3), c);
                cx.canvas
                    .fill_rect(Rect::new(x - 4, y + k * 7 - 1, 14, 3), c);
            }
        }
        Source::Place(Place::Trash) => {
            let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
            cx.canvas.fill_rect(Rect::new(x - 10, y - 9, 20, 2), c);
            cx.canvas.fill_rect(Rect::new(x - 3, y - 12, 6, 3), c);
            cx.canvas
                .stroke_round_rect(Rect::new(x - 8, y - 6, 16, 18), 2, 2, c);
        }
        Source::Recent => {
            let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
            cx.canvas
                .stroke_round_rect(Rect::new(x - 10, y - 10, 20, 20), 10, 2, c);
            cx.canvas.fill_rect(Rect::new(x - 1, y - 6, 2, 7), c);
            cx.canvas.fill_rect(Rect::new(x - 1, y - 1, 6, 2), c);
        }
        Source::Favourites => star_shape(cx, r.x + r.w / 2, r.y + r.h / 2, 11, c),
        Source::Place(Place::Card) => {
            // An SD card: its outline, the top right corner cut, and its
            // contacts along the top.
            let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
            cx.canvas
                .stroke_round_rect(Rect::new(x - 8, y - 11, 16, 22), 2, 2, c);
            for k in 0..3 {
                cx.canvas
                    .fill_rect(Rect::new(x - 5 + 3 * k, y - 8, 2, 5), c);
            }
            // The cut corner: steps a pixel wide, as the font's lines are.
            for k in 0..5 {
                cx.canvas
                    .fill_rect(Rect::new(x + 3 + k, y - 11 + k, 2, 2), c);
            }
        }
        Source::Plugins => {
            // A plug: two prongs, the body, the cable.
            let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
            cx.canvas.fill_rect(Rect::new(x - 5, y - 12, 3, 6), c);
            cx.canvas.fill_rect(Rect::new(x + 2, y - 12, 3, 6), c);
            cx.canvas
                .fill_round_rect(Rect::new(x - 9, y - 6, 18, 12), 3, c);
            cx.canvas.fill_rect(Rect::new(x - 1, y + 6, 3, 7), c);
        }
    }
}

/// A five-pointed star of outer radius `rad` centred on (x, y), drawn
/// through a coverage mask (4 x 4 samples a pixel), so no font needs the
/// star character.
pub(crate) fn star_shape(cx: &mut PaintCx, x: i32, y: i32, rad: i32, c: Color) {
    let n = (2 * rad + 1) as usize;
    let pts: Vec<(f32, f32)> = (0..10)
        .map(|i| {
            let a = std::f32::consts::PI * (i as f32 / 5.0) - std::f32::consts::FRAC_PI_2;
            let r = if i % 2 == 0 {
                rad as f32
            } else {
                rad as f32 * 0.45
            };
            (r * a.cos(), r * a.sin())
        })
        .collect();
    let inside = |px: f32, py: f32| {
        let mut inn = false;
        let mut j = pts.len() - 1;
        for i in 0..pts.len() {
            let (xi, yi) = pts[i];
            let (xj, yj) = pts[j];
            if (yi > py) != (yj > py) && px < (xj - xi) * (py - yi) / (yj - yi) + xi {
                inn = !inn;
            }
            j = i;
        }
        inn
    };
    let mut mask = vec![0u8; n * n];
    for my in 0..n {
        for mx in 0..n {
            let mut hits = 0u32;
            for sy in 0..4 {
                for sx in 0..4 {
                    let px = mx as f32 - rad as f32 + (sx as f32 + 0.5) / 4.0 - 0.5;
                    let py = my as f32 - rad as f32 + (sy as f32 + 0.5) / 4.0 - 0.5;
                    if inside(px, py) {
                        hits += 1;
                    }
                }
            }
            mask[my * n + mx] = (hits * 255 / 16) as u8;
        }
    }
    cx.canvas.blend_mask(x - rad, y - rad, n, n, &mask, c);
}

/// The ejected SD card's place: it can be taken out, and Use the card
/// again (B2c, board 7c).
fn paint_ejected(cx: &mut PaintCx, e: &Ejected, takes: bool) {
    let t = cx.theme.clone();
    cx.canvas
        .fill_round_rect(e.tick, e.tick.w / 2, t.surface.mix(t.good, 0.18));
    let mut tick = mpfree_ui::Shape::new(e.tick);
    let (x, y) = (e.tick.x as f32, e.tick.y as f32);
    tick.polyline(
        &[
            (x + 25.0, y + 38.0),
            (x + 32.0, y + 45.0),
            (x + 47.0, y + 28.0),
        ],
        4.0,
    );
    cx.canvas.blend_shape(&tick, t.good);
    cx.text(
        FontId::Bold,
        t.size_title,
        e.title,
        Align::Center,
        t.text,
        "The SD card can be taken out now",
    );
    // The join's line only when a take left a part on the card.
    let lines: &[&str] = if takes {
        &[
            "Recording carries on on the USB stick. Put the same card",
            "back in to join each take\u{2019}s two parts on the stick.",
        ]
    } else {
        &["Recording carries on on the USB stick."]
    };
    for (k, line) in lines.iter().enumerate() {
        let r = Rect::new(e.line.x, e.line.y + 24 * k as i32, e.line.w, 24);
        cx.text(
            FontId::Sans,
            t.size_small,
            r,
            Align::Center,
            t.text_dim,
            line,
        );
    }
    button(cx, e.again, Button::UseCardAgain.label(), false, false);
}

/// The files places' list and selected item.
fn paint_files(cx: &mut PaintCx, g: &Geo, s: &Screen) {
    let t = cx.theme.clone();
    // List.
    cx.panel(g.list);
    if s.can_go_back {
        let b = g.back.inset_xy(0, 6);
        cx.canvas.fill_round_rect(b, t.round(10), t.raised);
        cx.text(
            FontId::Bold,
            t.sized(TextRole::Title, t.size_title),
            b,
            Align::Center,
            t.text,
            "\u{2039}",
        );
    }
    // The path stops short of the head's note where there is one.
    let note_px = t.sized(TextRole::Annotation, t.size_small);
    let path_note_w = match (&s.path_note, g.list_buttons.is_empty()) {
        (Some(note), true) => {
            let px = t.sized(TextRole::Body, t.size_body);
            cx.measure(FontId::Sans, px, note) + 18
        }
        _ => 0,
    };
    let path_px = cx.fit_size(
        FontId::Bold,
        TextRole::Title,
        t.size_title,
        &s.path,
        g.path.w - path_note_w,
    );
    cx.text(FontId::Bold, path_px, g.path, Align::Left, t.text, &s.path);
    if let Some(note) = &s.list_note {
        paint_lines(
            cx,
            g.list_note.inset_xy(8, 0),
            FontId::Sans,
            note_px,
            20,
            t.text_dim,
            note,
        );
    }
    if let (Some(note), true) = (&s.path_note, g.list_buttons.is_empty()) {
        cx.text(
            FontId::Sans,
            t.sized(TextRole::Body, t.size_body),
            g.path.inset_xy(6, 0),
            Align::Right,
            t.text_dim,
            note,
        );
    }
    for (b, br) in &g.list_buttons {
        button(cx, *br, b.label(), false, matches!(b, Button::EmptyTrash));
    }
    cx.canvas.fill_rect(
        Rect::new(g.head.x, g.head.bottom() - 1, g.head.w, 1),
        t.outline,
    );
    let vis = g.visible();
    if let Some(e) = &g.ejected {
        paint_ejected(cx, e, s.card_takes_out);
    } else if s.rows.is_empty() {
        let msg = if s.busy {
            "Reading…"
        } else if SOURCES.get(s.source) == Some(&Source::Place(Place::Card)) {
            // Opening, why it didn't open, or an empty card.
            s.detail.kind.as_str()
        } else {
            "Nothing here yet"
        };
        cx.text(
            FontId::Sans,
            t.sized(TextRole::Body, t.size_body),
            g.rows,
            Align::Center,
            t.text_faint,
            msg,
        );
    }
    for (k, row) in s.rows.iter().enumerate().skip(s.top).take(vis) {
        let rr = g.row_rect(k - s.top);
        paint_row(cx, rr, row, s.selected == Some(k));
    }
    if s.rows.len() > vis {
        // A thin scroll bar.
        let track = Rect::new(g.rows.right() - 4, g.rows.y, 4, vis as i32 * ROW_H);
        cx.canvas.fill_round_rect(track, 2, t.outline);
        let h = (track.h * vis as i32 / s.rows.len() as i32).max(24);
        let y = track.y + (track.h - h) * s.top as i32 / (s.rows.len() - vis) as i32;
        cx.canvas
            .fill_round_rect(Rect::new(track.x, y, 4, h), 2, t.text_dim);
    }
    for (f, fr) in &g.filters {
        chip(cx, *fr, f.label(), *f == s.filter);
    }
    chip(cx, g.search, "Search", s.path.starts_with("Search: "));
    chip(cx, g.sort, s.sort.label(), s.sort == Sort::Newest);
    let clip = s.clipboard.as_deref().unwrap_or("");
    let mut status_at = g.status.inset_xy(4, 0);
    if !clip.is_empty() {
        cx.text(
            FontId::Sans,
            note_px,
            g.status.inset_xy(4, 0),
            Align::Right,
            t.text_dim,
            clip,
        );
        // The status line stops short of what was copied, never over it.
        let w = cx.measure(FontId::Sans, note_px, clip) + 24;
        status_at = status_at.take_left((status_at.w - w).max(0)).0;
    }
    if let Some((msg, bad)) = &s.status {
        // A size smaller where it would be cut short (to Compact's 14).
        let px = cx.fit_size(
            FontId::Sans,
            TextRole::Annotation,
            t.size_small,
            msg,
            status_at.w,
        );
        cx.text(
            FontId::Sans,
            px,
            status_at,
            Align::Left,
            if *bad { t.bad } else { t.text_dim },
            msg,
        );
    }
    // Detail.
    let head = if s.busy { "working…" } else { "" };
    draw::card_sized(cx, g.detail, "Selected", head);
    let d = &s.detail;
    let mut body = g.detail_body;
    let (title, rest) = body.take_top(38);
    let title_px = cx.fit_size(
        FontId::Bold,
        TextRole::Title,
        t.size_title,
        &d.title,
        title.w,
    );
    cx.text(FontId::Bold, title_px, title, Align::Left, t.text, &d.title);
    let (kind, rest) = rest.take_top(28);
    // With the pad map, the facts go on the kind's line, as one. Where it
    // is and the SD card's "Read only" line are left out: the path above
    // says both.
    let summary = g.map.is_some().then(|| {
        std::iter::once(d.kind.as_str())
            .chain(
                d.lines
                    .iter()
                    .filter(|(l, _)| l != "In" && l != "Read only")
                    .map(|(_, v)| v.as_str()),
            )
            .collect::<Vec<_>>()
            .join(" · ")
    });
    let mut line = summary.as_deref().unwrap_or(&d.kind);
    // At a bigger Text size the facts that don't fit are left off the end.
    while t.text_size.bigger() && cx.measure(FontId::Sans, note_px, line) > kind.w {
        match line.rsplit_once(" \u{b7} ") {
            Some((head, _)) => line = head,
            None => break,
        }
    }
    cx.text(FontId::Sans, note_px, kind, Align::Left, t.text_dim, line);
    body = rest;
    if let Some(o) = &d.overview {
        let (wave, rest) = body.take_top(130.min(body.h));
        paint_overview(cx, wave.inset_xy(0, 8), o, t.accent);
        body = rest;
    }
    if let (Some(m), Some(map)) = (&g.map, &s.pad_map) {
        paint_map(cx, m, map);
    }
    for (label, value) in d.lines.iter().filter(|_| g.map.is_none()) {
        if body.h < 30 {
            break;
        }
        let (line, rest) = body.take_top(32);
        // A fact's name at 16 px wants a little more room ("Last checked").
        let (l, v) = line.take_left(if t.text_size.bigger() { 124 } else { 110 });
        cx.text(FontId::Sans, note_px, l, Align::Left, t.text_dim, label);
        let px = cx.fit_size(FontId::Sans, TextRole::Value, t.size_body, value, v.w);
        cx.text(FontId::Sans, px, v, Align::Left, t.text, value);
        body = rest;
    }
    // The SD card's words under its lines (screen 8a).
    if !d.note.is_empty() && g.map.is_none() && body.h > 40 {
        let (_, words) = body.take_top(12);
        let words = match g.detail_buttons.first() {
            Some((_, br)) => words.take_top((br.y - words.y - 8).max(0)).0,
            None => words,
        };
        paint_lines(cx, words, FontId::Sans, note_px, 22, t.text_dim, &d.note);
    }
    for (b, br) in &g.detail_buttons {
        if s.detail.off.contains(b) {
            off_button(cx, *br, &detail_label(s, *b));
            continue;
        }
        let lit = match b {
            Button::Audition => s.audition,
            _ => false,
        };
        button(cx, *br, &detail_label(s, *b), lit, *b == Button::Delete);
    }
}

/// The pad map: the kit's bank, each pad with its sound's colour, the
/// pad picked outlined.
fn paint_map(cx: &mut PaintCx, m: &MapGeo, map: &crate::state::MapShown) {
    let t = cx.theme.clone();
    cx.text(
        FontId::Sans,
        t.sized(TextRole::Annotation, t.size_small),
        m.head,
        Align::Left,
        t.text_dim,
        &map.title.to_uppercase(),
    );
    if map.banks > 1 {
        button(cx, m.prev, "‹", false, false);
        button(cx, m.next, "›", false, false);
    }
    for (cell, r) in map.cells.iter().zip(&m.cells) {
        let r = *r;
        match &cell.name {
            Some(name) => {
                cx.canvas.fill_round_rect(r, t.round(8), t.raised);
                if let Some(c) = draw::sound_color(name) {
                    cx.canvas.fill_round_rect(
                        Rect::new(r.x, r.y + 6, 4, r.h - 12),
                        2,
                        t.content(c),
                    );
                }
            }
            None => cx.canvas.stroke_round_rect(r, t.round(8), 1, t.outline),
        }
        if cell.picked {
            cx.canvas.stroke_round_rect(r, t.round(8), 2, t.accent);
        }
        let inner = r.inset_xy(10, 6);
        let (top, bottom) = inner.take_top(inner.h / 2);
        let px = t.sized(TextRole::Annotation, t.size_small);
        cx.text(
            FontId::Sans,
            px,
            top,
            Align::Left,
            if cell.picked { t.accent } else { t.text_dim },
            &cell.label,
        );
        let (name, ink) = match (&cell.name, cell.picked) {
            (Some(n), _) => (n.clone(), t.text),
            (None, true) => ("empty · picked".to_string(), t.accent),
            (None, false) => ("empty".to_string(), t.text_faint),
        };
        let name = cx.fonts.face(FontId::Sans).fit(px, &name, bottom.w);
        cx.text(FontId::Sans, px, bottom, Align::Left, ink, &name);
    }
}

/// Over everything: the keyboard, a question, the Export panel.
fn paint_over(cx: &mut PaintCx, r: Rect, s: &Screen) {
    let t = cx.theme.clone();
    // Over everything: the keyboard or a question.
    match &s.modal {
        Modal::None => {}
        Modal::Keyboard {
            title,
            text,
            shift,
            purpose,
        } => {
            cx.canvas.fill_rect(r, t.bg.with_alpha(200));
            let to = save_to_of(&s.modal);
            let k = keyboard_geo(r, to.is_some());
            cx.canvas.fill_round_rect(k.card, t.radius, t.surface);
            cx.canvas.stroke_round_rect(k.card, t.radius, 1, t.outline);
            cx.text(
                FontId::Bold,
                t.size_body,
                k.title,
                Align::Left,
                t.text_dim,
                title,
            );
            cx.canvas.fill_round_rect(k.field, t.round(10), t.raised);
            if *purpose == crate::state::Purpose::SetNotes {
                // A song's notes run to 240 characters: the field shows
                // the last three lines, with the count at its right.
                let count = format!(
                    "{} / {}",
                    text.chars().count(),
                    mpfree_library::sets::MAX_NOTES
                );
                let (num, body) = k.field.inset_xy(18, 2).take_right(90);
                cx.text(
                    FontId::Sans,
                    t.size_small * 0.86,
                    num,
                    Align::Right,
                    t.text_faint,
                    &count,
                );
                let lines = wrap(cx, FontId::Sans, t.size_small, text, body.w - 12);
                let lh = 20;
                let shown = &lines[lines.len().saturating_sub(3)..];
                let mut end = (body.x, body.y + 2);
                for (i, l) in shown.iter().enumerate() {
                    let r = Rect::new(body.x, body.y + 2 + i as i32 * lh, body.w, lh);
                    let w = cx.text(FontId::Sans, t.size_small, r, Align::Left, t.text, l);
                    end = (body.x + w + 2, r.y);
                }
                cx.canvas.fill_rect(
                    Rect::new(end.0.min(body.right() - 4), end.1 + 2, 2, lh - 4),
                    t.accent,
                );
            } else {
                let tw = cx.text(
                    FontId::Sans,
                    t.size_title,
                    k.field.inset_xy(18, 0),
                    Align::Left,
                    t.text,
                    text,
                );
                let cx0 = k.field.x + 18 + tw + 2;
                cx.canvas.fill_rect(
                    Rect::new(
                        cx0.min(k.field.right() - 12),
                        k.field.y + 16,
                        2,
                        k.field.h - 32,
                    ),
                    t.accent,
                );
            }
            if let (Some(d), Some(to)) = (&k.drives, to) {
                paint_save_to(cx, d, to);
            }
            for (key, kr) in &k.keys {
                let lit = *key == Key::Shift && *shift || *key == Key::Done;
                let label = match (key, to) {
                    // Save as with Save to says where it saves.
                    (Key::Done, Some(to)) if to.card => "Save on the SD card".to_string(),
                    (Key::Done, Some(_)) => "Save on the USB stick".to_string(),
                    _ => key_label(*key, *shift),
                };
                button(cx, *kr, &label, lit, false);
            }
        }
        Modal::Confirm { text, what } => {
            cx.canvas.fill_rect(r, t.bg.with_alpha(200));
            let a = confirm_geo(r, what);
            cx.canvas.fill_round_rect(a.card, t.radius, t.surface);
            cx.canvas.stroke_round_rect(a.card, t.radius, 1, t.outline);
            let body = confirm_body(what);
            cx.text(
                FontId::Bold,
                t.size_title,
                a.text,
                if body.is_empty() {
                    Align::Center
                } else {
                    Align::Left
                },
                t.text,
                text,
            );
            let mut y = a.body.y;
            let line = 28;
            for (words, faint) in &body {
                let ink = if *faint { t.text_dim } else { t.text };
                for l in wrap(cx, FontId::Sans, t.size_body, words, a.body.w) {
                    let lr = Rect::new(a.body.x, y, a.body.w, line);
                    if lr.bottom() <= a.body.bottom() + 1 {
                        cx.text(FontId::Sans, t.size_body, lr, Align::Left, ink, &l);
                    }
                    y += line;
                }
                y += 6;
            }
            // Screen 4b's box: the takes still on the card.
            if let (Some(nr), Some((head, words))) = (a.note, confirm_note(what)) {
                cx.canvas.fill_round_rect(nr, t.round(10), t.bg);
                let inner = nr.inset_xy(16, 10);
                let (hr, wr) = inner.take_top(26);
                cx.text(FontId::Bold, t.size_small, hr, Align::Left, t.warn, &head);
                let mut y = wr.y;
                for l in wrap(cx, FontId::Sans, t.size_small, &words, wr.w) {
                    cx.text(
                        FontId::Sans,
                        t.size_small,
                        Rect::new(wr.x, y, wr.w, 22),
                        Align::Left,
                        t.text_dim,
                        &l,
                    );
                    y += 22;
                }
            }
            if let Some(right) = what.pick() {
                // Screens 4b and 5b: the right-hand button lit, and the
                // wheel's pick outlined.
                let (no, yes) = match what {
                    crate::state::Confirm::OpenedEarlier(_) => ("Earlier saves", "OK"),
                    crate::state::Confirm::CardChecked(_) => ("Not now", "Repair\u{2026}"),
                    crate::state::Confirm::RepairCard(_) => ("Cancel", "Repair the card"),
                    _ => ("Cancel", "Save on the USB stick"),
                };
                button(cx, a.no, no, false, false);
                // Screen 8c's repair can change files anywhere on the
                // card: drawn as Delete is, never lit.
                let danger = matches!(what, crate::state::Confirm::RepairCard(_));
                button(cx, a.yes, yes, !danger, danger);
                let on = if right { a.yes } else { a.no };
                cx.canvas.stroke_round_rect(on, t.round(10), 2, t.text);
                return paint_export_over(cx, r, s);
            }
            button(cx, a.no, "Cancel", false, false);
            let yes = match what {
                crate::state::Confirm::Delete(_) => "Move to Trash",
                crate::state::Confirm::DeleteForGood(_) => "Delete for good",
                crate::state::Confirm::EmptyTrash => "Delete for good",
                crate::state::Confirm::Open(_) | crate::state::Confirm::OpenVersion(..) => "Open",
                crate::state::Confirm::NewProject => "New project",
                crate::state::Confirm::PlaySet(..) => "Play set",
                crate::state::Confirm::ReplacePreset { .. } => "Replace",
                crate::state::Confirm::OpenWhatReads(_) => "Open what reads",
                crate::state::Confirm::SaveCardOut(_) => "Save on the USB stick",
                crate::state::Confirm::OpenedEarlier(_) => "OK",
                crate::state::Confirm::CardChecked(_) => "Repair\u{2026}",
                crate::state::Confirm::RepairCard(_) => "Repair the card",
            };
            button(cx, a.yes, yes, false, true);
        }
    }
    paint_export_over(cx, r, s);
}

/// The Export panel, over everything.
fn paint_export_over(cx: &mut PaintCx, r: Rect, s: &Screen) {
    if let Some(p) = &s.export {
        paint_export(cx, r, p);
    }
}
