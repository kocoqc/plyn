//! Owned Home page for restructure phase 8.
//!
//! The instance owns carousel, snap and render motion. The input engine owns the only focus and
//! every group cursor; this module reads them through `Cx::focus` and never mirrors them. Catalog
//! reads come exclusively from the rig-retained `HubsView`, and stable provider/item identities
//! are interned into `HomeMemory` so reorder and eviction preserve meaning rather than position.
//! Shared top chrome is container-owned: Home declares the strip doors and handles semantic strip
//! activation, but neither draws the bar nor stores a bar cursor.
//! The container's first-`Cover`/last-`Uncover` lifecycle pauses hero auto-rotation beneath every
//! modal style and restarts its countdown when the page becomes active again.

use std::borrow::Cow;
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use plx_data::pms::{HeroRef, HubIdentity, HubRef, HubsView, HubsViewKey, PmsMovie};
use plx_ui::a11y::{A11y, A11yPath, Role as A11yRole, Seg};
use plx_data::stores::hubs::HubsCmd;
use plx_data::stores::{StoreCmd, StoreId, StoreWork};
use plx_ui::cards::{self as ui_cards, RowStyle};
use plx_ui::cards::{CardSource, SectionFrame, Shelf};
use plx_ui::consts::*;
#[cfg(test)]
use plx_ui::hstack::Item;
use plx_ui::frame::Budget;
use plx_ui::hero_logo::{self, HeroLogo, LogoRung};
use plx_ui::decision_alert::AlertAnswers;
use plx_ui::decision_prompt::{DecisionPrompt, PromptStep};
use plx_ui::hold_hint::{HintInput, HoldHint};
use plx_ui::icons::Icon;
use plx_ui::linked_heading::{self, LinkedHeading};
use plx_ui::landing_hero::{
    dominant_scrim_ink, first_sentence, home_rows, home_shade, home_synopsis, shelf_fade, COL_W as HERO_COL_W, HOME_LABEL_H, SHELF_TOP,
};
use plx_machine::machine::{
    Canon, Cx, Delivery, Edge, Effects, EntryId, FocusKey, Fx, GroupId, Handled, InputEvent,
    InputKind, InstanceId, Key, LogicalState, Machine, MachineId, Measure, PressRead, Tick,
};
use plx_machine::present::{PresentEvent, Provenance};
use plx_ui::screen::{
    Activate, At, AxisMask, By, Dir, DrawFrame, EdgeRule, ElemKind, Enter, FocusTarget, Focusable,
    GroupKind, GroupSpec, Hover, Link, Placed, RenderStrategy, Screen, ScreenEvent, Seat, Step,
    Stop,
};
use plx_ui::theme;
use plx_ui::widgets::{
    AmbientWash, Art, Button, CtlPop, PageGround,
    StatusKind, StatusOverlay,
};
use plx_ui::{hero_alpha, on_axis, Env, Painter, Rect, Spring, View};
#[cfg(test)]
use plx_ui::widgets::{CircleButton, ControlPalette};

use super::clock_readout::ClockWatch;

/// A paging command for a hub, when the hub has a listing identity to page by.
fn hub_page_cmd(hub: &HubRef<'_>,
    make: impl FnOnce(plx_plex::plex::ServerId, String, String) -> HubsCmd) -> Option<HubsCmd> {
    match hub.identity {
        Some(HubIdentity::Identifier { sid, id, key }) => Some(make(sid, id.into(), key.into())),
        // The merged deck is every server's lane, so the ask names no server of its own: the store
        // reads whichever lanes the move needs. Any card's server fills the slot the command has.
        Some(HubIdentity::ContinueWatching) => hub.items.first()
            .map(|m| make(m.sid, "home.continue".into(), String::new())),
        _ => None,
    }
}
use super::plaintext_question::{self, AlertStep, Near, OfferWatch, PlaintextAlert};
use super::registry::{
    key_cap, tile_facts, unlive_excess, Compaction, EvictOrder, KEY_PRUNE_BATCH, AppFx, AppMsg, ContentArg, ContentReq, HomeCmd, HomeGroupKey, HomeHubIdentity, HomeItemIdentity, HomeItemKey, HomeLike,
    HomeMemory, HomeReq, HomeTab, LoopReq, PageMemory, PlayIntent, RowDiff, RowSeats,
};

const HERO_GROUP: GroupId = GroupId(0);
const FIRST_HUB_GROUP: u32 = 0x100;
const HERO_PLAY_ELEM: u32 = 0;
const HERO_INFO_ELEM: u32 = 1;
/// The Watchlist bookmark disc (`plx_appkit::watchlist_disc`): present only for a hero with a
/// Watchlist-takeable title ([`PmsMovie::watchlist_subject`]), second in the row, after Play.
const HERO_WATCHLIST_ELEM: u32 = 2;
const FIRST_ITEM_ELEM: u32 = 0x1000;
/// A collection shelf's linked heading (`ui::linked_heading`) is keyed off its shelf's group: the
/// heading's group AND its one element are `HEADING_BASE | shelf group`. Both derive from the
/// interned hub group, so they survive reorder and page memory without a registry of their own;
/// item elements and hub groups stay below this bit.
const HEADING_BASE: u32 = 0x8000_0000;
/// A shelf's trailing "Xem thêm" tile is keyed off its shelf's group the same way:
/// `SEEMORE_BASE | shelf group`, in the row's own group after its last card. Item
/// elements and hub groups stay below this bit too (the asserts at their minting).
const SEEMORE_BASE: u32 = 0x4000_0000;
/// The tile's label. There is no Vietnamese locale to localize it through (the shipped
/// locales carry no `vi`), and the row it most serves already wears a hardcoded
/// Vietnamese title (`Phim Việt Nam`, `plx_data::pms::VIETNAM_HUB_ID`'s shelf): the
/// owner's customization, spelled once here.
const SEE_MORE_LABEL: &str = "Xem thêm";
/// The hero's control slots: Play, Info and the Watchlist disc. A SLOT is a control's identity
/// (`Located::Hero(slot)`, its pop spring); its POSITION in the row is [`HomeScreen::hero_slots`].
const HERO_NBTN: usize = 3;
/// "Connect without encryption?" over the failure read-out (`screens::plaintext_question`): its
/// group sits between the hero's and the first hub's, its two answers below the first item key.
const PLAINTEXT_GROUP: GroupId = GroupId(0xF0);
const PLAINTEXT_CANCEL_ELEM: u32 = 0x0F00;
const PLAINTEXT_CONNECT_ELEM: u32 = 0x0F01;
/// Exit confirmation (owner, 2026-12-16): Back at Home's root / EXIT asks
/// "Thoát ứng dụng?" with Hủy / Thoát. No Vietnamese locale ships, so the
/// owner's words are spelled here like `SEE_MORE_LABEL`.
const EXIT_GROUP: GroupId = GroupId(0xF1);
const EXIT_CANCEL_ELEM: u32 = 0x0F10;
const EXIT_AFFIRM_ELEM: u32 = 0x0F11;
const EXIT_ANSWERS: AlertAnswers =
    AlertAnswers::new(EXIT_GROUP, EXIT_CANCEL_ELEM, EXIT_AFFIRM_ELEM, "cancel", "exit");

/// Parent/container semantic strip keys. Positions are deliberately not encoded here.
pub const STRIP_HOME_ELEM: u32 = plx_ui::dispatch::STRIP_BASE;
pub const STRIP_MOVIES_ELEM: u32 = plx_ui::dispatch::STRIP_BASE + 1;
pub const STRIP_SHOWS_ELEM: u32 = plx_ui::dispatch::STRIP_BASE + 2;
pub const STRIP_SEARCH_ELEM: u32 = plx_ui::dispatch::STRIP_BASE + 3;
pub const STRIP_ACCOUNT_ELEM: u32 = plx_ui::dispatch::STRIP_BASE + 4;
pub const STRIP_WATCHLIST_ELEM: u32 = plx_ui::dispatch::STRIP_BASE + 5;
pub const STRIP_LIVETV_ELEM: u32 = plx_ui::widgets::TAB_KEY_LIVETV;
/// The scan mark after Search: an action, not a destination (`LoopReq::ScanLibraries`).
pub const STRIP_SCAN_ELEM: u32 = plx_ui::widgets::TAB_KEY_SCAN;

const MAX_ITEMS: usize = plx_data::pms::MAX_SHELF_ITEMS;
/// **How much of a resting shelf's posters must stand above the bottom margin for the pointer to take
/// focus onto them**, from the poster's top (0..1). The page rests the focused shelf at one fixed
/// line (`ShelfColumn::rest`), so the shelf below it stands cut by the bottom margin by a few tens of px
/// and the shelf above it is off the top: a rule that wanted a shelf WHOLE on screen
/// left the pointer nothing it could take focus onto (a shelf cut by the TOP still never takes it,
/// so one passing under the pointer on its way off does not steal focus). The wheel moves the
/// focus shelf by shelf either way (`bridge::wheel_input`, an Up or Down key).
const POINTER_REACH: f32 = 0.5;

const HERO_FLIP_CD: f32 = 0.35;
/// Seconds the billboard rests before it advances. It counts only while the page stands at the hero
/// and focus is on the hero or nothing: [`HomeScreen::row_holds_focus`] says when a shelf holds it still.
const HERO_AUTO_S: f32 = 8.0;
/// How near its target (px) a shelf's horizontal glide and the page's vertical reveal have to be
/// before the focused tile counts as RESTED for the hold hint's dwell.
const HINT_REST_PX: f32 = 0.5;
const K_SLIDE: f32 = 130.0;
const HERO_SLIDE_REST_PX: f32 = 0.5;
/// How near its target the snap dive has to be, in snap units (0 = hero, 1 = grid), before this
/// page calls the dive over — **together with [`SNAP_REST_VEL`], never alone.** `K_SNAP` is
/// critically damped, so the dive spends its last dozen frames inside any position threshold worth
/// picking while the picture is still visibly moving. Read by the present gate.
const SNAP_REST_POS: f32 = 0.002;
/// The velocity half of [`SNAP_REST_POS`], in snap units per second — the term that sees the
/// critically damped tail the position test is blind to.
const SNAP_REST_VEL: f32 = 0.01;
#[cfg(test)]
const HERO_PREFETCH: usize = 1;
const HERO_ART_CULL: f32 = 0.996;
const HERO_WASH_W: [f32; 4] = [0.55, 0.55, 0.40, 0.40];

#[cfg(test)]
const HERO_ROW_Y: f32 = theme::hero::HOME_ACTIONS_Y;
/// Where a focused shelf rests on the grid page: below the sticky focus-preview header
/// ([`HomeScreen::draw_preview_header`]), whose info block ends at the hero ladder's foot
/// (~402) — the shelf's heading (base − TITLE_DY) stands clear under it, and a portrait
/// poster's foot plus caption still fit above the bottom margin with the next heading peeking.
const PREVIEW_REST_Y: f32 = 533.0;
/// Top of the header's lone Play button (owner, 2026-12-15): in the empty area
/// under the synopsis, above the focused row's heading (cap top
/// `PREVIEW_REST_Y - TITLE_DY` = 499, rising ~17 px when a left-edge poster
/// pops). The old slide's row stood at 432, whose 60 px pill would cover
/// that heading; 412 ends at 472, clear of it even popped
/// (`CTRL_FOCUS_SCALE`), and clear of the copy block's foot (402).
const PLAY_Y: f32 = 412.0;
/// Shelves are clipped below this line on the grid page: an incoming row
/// scrolls in UNDER the sticky header, never over its copy (owner video,
/// 2026-12-15: Continue Watching posters slid over the title/synopsis).
const GRID_CLIP_Y: f32 = PLAY_Y + HERO_CTRL_D + 2.0;

/// **A shelf's draw alpha on the way to the grid page** (owner, 2026-12-15): once the dive
/// lands, the focused shelf stands and the NEXT row peeks below it (heading plus a poster
/// sliver at the bottom edge, like Plex, so the viewer knows more content stands below) —
/// the rows above and further below are hidden completely so their posters never cover the
/// backdrop or the sticky header's description. They fade out with the dive (`sp`), so the
/// hero page keeps its peeking first shelf, and with no shelf focused nothing is hidden.
/// The peek is drawn before the 20% dim overlay, so it sits under the dim like every
/// non-focused poster; only the focused poster repaints bright over it.
#[cfg(test)]
fn shelf_row_alpha(row: usize, focused: Option<usize>, sp: f32) -> f32 {
    shelf_row_alpha_at(row, focused, sp, PREVIEW_REST_Y)
}

/// [`shelf_row_alpha`] at the row's live `base_y`. On the grid page
/// (`sp` 1) a row above the focused one (or past the peeking next row) is
/// GONE at once — no crossfade: the outgoing shelf ghosted faintly behind
/// the header/backdrop while scrolling down (owner photo, 2026-12-15).
/// Only the dive itself fades it, so the hero page keeps its peeking shelf.
fn shelf_row_alpha_at(row: usize, focused: Option<usize>, sp: f32, _base_y: f32) -> f32 {
    match focused {
        Some(f) if row != f && row != f + 1 => (1.0 - sp).clamp(0.0, 1.0),
        _ => 1.0,
    }
}

/// How much of the next row's posters shows at the bottom edge on the grid
/// page (owner photo of Plex, 2026-12-15): its heading stands whole above
/// the sliver, clear of the focused row's caption.
const NEXT_ROW_PEEK_SLIVER: f32 = 28.0;
/// The most [`shelf_peek_dy`] pulls a row up: enough for the two-line
/// caption band's pitch, never so much that the peek heading reaches the
/// focused row's posters.
const NEXT_ROW_PEEK_PULL_MAX: f32 = 72.0;

/// **The next row's peek pull** (owner, 2026-12-15): at rest one pitch under
/// the focused row, the next row's heading barely crosses the bottom edge
/// and its posters not at all, so it is DRAWN pulled up until a
/// [`NEXT_ROW_PEEK_SLIVER`] of poster shows. Draw-only — layout, scroll
/// targets and pointer stops keep the natural geometry (the peek takes no
/// stops while a shelf holds focus). The pull is a function of `base_y`
/// alone, easing out over the last stretch of travel, so a row scrolling
/// into the focused rest (or out of it, becoming the peek) never jumps;
/// the hero page (`sp` 0) is never pulled.
fn shelf_peek_dy(base_y: f32, sp: f32) -> f32 {
    let want = ((SCR_H - NEXT_ROW_PEEK_SLIVER) - (base_y + CARD_DY))
        .clamp(-NEXT_ROW_PEEK_PULL_MAX, 0.0);
    let travel = ((base_y - PREVIEW_REST_Y) / 240.0).clamp(0.0, 1.0);
    want * travel * sp.clamp(0.0, 1.0)
}

/// **The snap the backdrop ART rides** (owner, 2026-12-15): while a shelf card holds
/// focus the preview backdrop stands wide behind the sticky header on EVERY row, so
/// the art does not fade/shift away with the dive (`snap` 1 on the grid page used to
/// cull it, leaving the lower rows on a flat wash). Off the shelves the carousel art
/// rides the dive as before.
fn backdrop_art_snap(snap: f32, preview: bool) -> f32 {
    if preview { 0.0 } else { snap }
}

/// **The backdrop shade's strength**: full while a preview backdrop stands (the
/// dominant-colour gradient keeps the header copy readable over the art on any row),
/// else it fades out with the hero.
fn backdrop_shade_k(hero_a: f32, art_a: f32, preview: bool) -> f32 {
    if preview { art_a } else { hero_a * art_a }
}

/// **The 20% dim below the info header** (owner, 2026-12-15): full strength
/// whenever a shelf card holds focus — hero page and grid page, every row; the
/// header above it and the focused poster repainted over it stay bright.
fn dim_alpha(shelf_focused: bool) -> f32 {
    if shelf_focused { 0.20 } else { 0.0 }
}

/// The sticky header's dominant-colour gradient strength over the backdrop art:
/// a tint for readability, never an opaque cover (0.94 hid the art entirely).
const PREVIEW_HEADER_INK_A: f32 = 0.50;
const HERO_CTRL_D: f32 = StatusOverlay::CTRL_H;
#[cfg(test)]
const SOURCE_PAD: f32 = theme::space::XS;

/// Each row's `motion` bytes are its `Shelf`'s (`Shelf::write`), the L0 row's motion write unchanged
/// (`base_y` included), so the text, `SCREEN_SHAPES_PIN` and the replay anchors stay what they were;
/// the primitive's name is split only so the `cards` gate does not read a shape string as a use of it.
pub const SHAPE: &str = concat!("HomeScreen{snap_target:f32,snap:{pos:f32,vel:f32},hero_flip_cd:f32,hero_auto:f32,covered:bool,visible_activation:Option<u32>,cta_available:bool,strip_chosen:bool,next_group:u32,next_elem:u32,groups:[HomeGroupKey{identity:HomeHubIdentity,group:u32}],items:[HomeItemKey{identity:HomeItemIdentity,elem:u32,last_row:u32,last_col:u32}],carousel:Option<(sid:u32,rk:str)>,outgoing:Option<(sid:u32,rk:str)>,hero_slide:{pos:f32,vel:f32},hero_dir:f32,hero_pop:{sp:[Spring{pos:f32,vel:f32};3],focused:Option<u32>},projected_generation:Option<u32>,grid:{scroll_y:{pos:f32,vel:f32},scroll_target:f32,rows:[{identity:HomeHubIdentity,group:u32,elems:[u32],motion:Card", "Row{scale:[Spring;24],overflow:Spring,scroll_x:Spring,lift:Spring,band:Spring,focus:i32,base_y:f32}}]},restored_scroll:[(group:u32,scroll:f32)],restore_reveal:bool}");

/// Work a sync did, by kind: index entries inserted, whole-index rebuilds, `elem_at` writes, and
/// sweeps of the item key table.
#[cfg(test)]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
struct SyncCost {
    index_inserts: usize,
    index_rebuilds: usize,
    elem_at_writes: usize,
    sweeps: usize,
}

#[derive(Clone)]
struct HubProjection {
    identity: HomeHubIdentity,
    group: GroupId,
    elems: Vec<u32>,
    /// The row is a descriptor: its `elems` are placeholder slots, minted when the ring released it.
    placeholders: bool,
    /// Where the row's linked heading leads: the collection a promoted `custom.collection.*` hub
    /// lists, classified once per publication. Every other row is unlinked and keeps its plain
    /// heading.
    link: Option<plx_plex::plex::collections::CollectionRef>,
    /// Where the row's trailing "Xem thêm" tile leads, classified with `link` at projection;
    /// `None` — no tile — where no real destination exists (Continue Watching, a whole-server
    /// hub, a descriptor). Derived from the identity, key, link and cards, so a kept
    /// projection's tile is still its row's.
    see_more: Option<SeeMoreDest>,
    /// The row's title, which the link above was classified from.
    title: String,
    /// The cards the projection was made from (an `Arc` clone each, none for a descriptor): the row
    /// is the same row, and needs no projecting again, while the next publication holds the very
    /// same cards (`Arc::ptr_eq`) in the same order. A pointer, not a rating key: a card the
    /// server answered again is a new card even when it reads alike.
    cards: Vec<Arc<PmsMovie>>,
    /// The key table was edited from outside a projection (a restore, an adopted show) since this
    /// row was projected, so its `elems` and the places its keys remember may no longer be the
    /// table's: the row is projected again, whatever the next publication holds. Only
    /// [`HomeScreen::invalidate_projection`] sets it, and a projection is always built unset.
    stale: bool,
}

/// **Where a shelf's "Xem thêm" tile leads**: the full listing behind the row, by the route
/// that already exists for it. A collection row's tile and its linked heading open the same
/// collection page; Live TV's tile is its tab; every library row opens that library's grid
/// fresh (`HomeReq::SeeMore` — `recent` orders by date added, `country` is the Vietnamese
/// row's own filter tag).
#[derive(Clone, PartialEq, Eq, Debug)]
enum SeeMoreDest {
    Collection(plx_plex::plex::collections::CollectionRef),
    LiveTv,
    Library {
        sid: plx_plex::plex::ServerId,
        section: i64,
        recent: bool,
        country: Option<String>,
    },
}

impl HubProjection {
    /// Cards in the row as focus walks it: the window's cards plus the tile, when it has one.
    fn row_len(&self) -> usize {
        self.elems.len() + usize::from(self.see_more.is_some())
    }
    /// The element at column `col` of that walk (the tile stands after the last card).
    fn elem_at_col(&self, col: usize) -> Option<u32> {
        match self.elems.get(col) {
            Some(elem) => Some(*elem),
            None if col == self.elems.len() && self.see_more.is_some() =>
                Some(SEEMORE_BASE | self.group.0),
            None => None,
        }
    }
}

/// **Classify a hub row's "Xem thêm" destination**, or `None` where none is real. In order:
/// a promoted collection opens its collection; Live TV its tab; the synthetic Vietnamese
/// row the country-filtered listing its key names (the first contributing library's — the
/// row merges every movie library, the destination is that library's full filtered list);
/// a Recently Added row its library, newest first; any other row that names one library
/// (its identifier/key, else every card sharing one section) that library's grid. Continue
/// Watching and the whole-server hubs have no fuller page than the row itself — the deck
/// already pages — so they get no tile rather than a dead end, and neither do descriptors,
/// ephemeral rows or rows whose cards name no single library.
fn see_more_dest(
    hub: &HubRef<'_>,
    link: Option<&plx_plex::plex::collections::CollectionRef>,
    placeholders: bool,
) -> Option<SeeMoreDest> {
    if placeholders || hub.items.iter().all(|item| item.rk.is_empty()) {
        return None;
    }
    if let Some(link) = link {
        return Some(SeeMoreDest::Collection(link.clone()));
    }
    let Some(HubIdentity::Identifier { sid, id, key }) = hub.identity else {
        return None;
    };
    if id == plx_data::livetv::LIVE_TV_HUB {
        return Some(SeeMoreDest::LiveTv);
    }
    if matches!(id, plx_data::pms::VIETNAM_HUB_ID
        | plx_data::pms::MOVIES_HUB_ID | plx_data::pms::SHOWS_HUB_ID)
    {
        // The synthetic rows' key is the first contributing library's listing:
        // `/library/sections/{section}/all?type=1&country={tag}&sort=addedAt:desc`
        // (Vietnamese) or without the country term (Movies / TV Shows).
        let section = key.strip_prefix("/library/sections/")
            .and_then(|rest| rest.split('/').next())
            .and_then(|section| section.parse::<i64>().ok())?;
        let country = key.split(['?', '&'])
            .find_map(|term| term.strip_prefix("country="))
            .filter(|tag| !tag.is_empty() && tag.bytes().all(|b| b.is_ascii_digit()));
        if id == plx_data::pms::VIETNAM_HUB_ID && country.is_none() {
            return None;
        }
        // The Vietnamese row opens newest-first; Movies / TV Shows open in the library's
        // own current sort, the order their row already follows.
        return Some(SeeMoreDest::Library {
            sid, section,
            recent: id == plx_data::pms::VIETNAM_HUB_ID,
            country: country.map(str::to_owned),
        });
    }
    if plx_plex::plex::library_order::is_whole_server_hub(id) {
        return None;
    }
    let recent = (plx_plex::plex::hub_title::is_recently_added_hub(id)
        && matches!(id, "home.movies.recent" | "home.television.recent"))
        || plx_plex::plex::hub_title::PER_LIBRARY_PREFIXES.iter()
            .any(|prefix| id.starts_with(prefix));
    let section = plx_plex::plex::library_order::hub_library(id, key)
        .filter(|section| *section != 0)
        .or_else(|| {
            // The cards decide, as `ShelfLibrary` lets them: one server, one section, and
            // library titles (a music/photos row's cards are not movie/show kinds, and its
            // library has no grid here to open).
            let first = hub.items.iter().find(|item| !item.rk.is_empty())?;
            (first.sec != 0
                && hub.items.iter().filter(|item| !item.rk.is_empty()).all(|item|
                    item.sid == sid && item.sec == first.sec
                        && matches!(item.kind, plx_data::pms::KIND_MOVIE
                            | plx_data::pms::KIND_SHOW | plx_data::pms::KIND_SEASON
                            | plx_data::pms::KIND_EPISODE | plx_data::pms::KIND_COLLECTION)))
                .then_some(first.sec)
        })?;
    Some(SeeMoreDest::Library { sid, section, recent, country: None })
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Located {
    Hero(usize),
    Item(usize, usize),
    /// A collection shelf's linked heading, by row.
    Heading(usize),
    /// A shelf's trailing "Xem thêm" tile, by row.
    SeeMore(usize),
}

impl Located {
    /// On the shelves (a card or a linked heading) rather than the hero.
    fn on_grid(self) -> bool {
        matches!(self, Self::Item(..) | Self::Heading(_) | Self::SeeMore(_))
    }
}

fn heading_group(shelf: GroupId) -> GroupId {
    GroupId(HEADING_BASE | shelf.0)
}

fn heading_elem(shelf: GroupId) -> u32 {
    HEADING_BASE | shelf.0
}

fn see_more_elem(shelf: GroupId) -> u32 {
    SEEMORE_BASE | shelf.0
}

struct Grid {
    /// One shelf per published row: `shelves.len() == rows.len()` once `sync_catalog` returns.
    shelves: Vec<Shelf>,
    scroll_y: Spring,
    scroll_target: f32,
}

impl Grid {
    fn new() -> Self {
        Self {
            shelves: Vec::new(),
            scroll_y: Spring::at(0.0),
            scroll_target: 0.0,
        }
    }

    /// The y the layout gave row `row` (a stale row index reads a shelf at rest).
    fn base_y(&self, row: usize) -> f32 {
        self.shelves.get(row).map_or(0.0, Shelf::base_y)
    }

    /// How far the row's heading has risen to clear the focused tile.
    fn lift(&self, row: usize) -> f32 {
        self.shelves.get(row).map_or(0.0, Shelf::heading_lift)
    }

    fn under_band(&self, row: usize) -> f32 {
        self.shelves.get(row).map_or(0.0, Shelf::under_band)
    }

    fn scroll_x(&self, row: usize) -> f32 {
        self.shelves.get(row).map_or(0.0, Shelf::scroll)
    }
}

/// **The ground the hero's controls are keyed to, and how it moves.** The reading is the pixels
/// under the action row ([`plx_gfx::gfx::sample_control_ground`], latched, a frame or two late); it
/// used to key the Play pill the moment it landed, so after a flip the pill kept the PREVIOUS page's
/// tint while the background had already turned, then popped to the new one (owner, v0.10.0 rc1:
/// "when the page flips play button tint falls behind the actual page color"). The key now
/// dissolves toward each reading at the wash's own rate ([`AmbientWash::K`]) -- the controls take the
/// colour in step with the ground they stand on -- and a page sliding AWAY keeps the key it had
/// ([`Self::leaving`]) rather than following the page that replaces it.
#[derive(Default)]
struct HeroTint {
    /// The latest reading the draw was answered with. Written by the draw (a `Cell`: the draw reads
    /// the screen by `&self`), read by [`Self::step`].
    read: Cell<Option<[f32; 3]>>,
    key: [Spring; 3],
    primed: bool,
    /// The key the outgoing page's controls keep while it slides away.
    leaving: Option<[f32; 3]>,
}

impl HeroTint {
    /// The eased key, `None` until the first reading.
    fn key(&self) -> Option<[f32; 3]> {
        self.primed.then(|| self.key.map(|s| s.pos))
    }

    /// Dissolve toward the latest reading (the first one is taken whole: there is nothing to dissolve from).
    fn step(&mut self, dt: f32) {
        let Some(target) = self.read.get() else { return };
        if !self.primed {
            for (spring, v) in self.key.iter_mut().zip(target) {
                spring.jump(v);
            }
            self.primed = true;
            return;
        }
        // decorative, like the wash's own dissolve: must not hold the page-freeze snapshot
        plx_machine::motion::report::decorative(|| {
            for (spring, v) in self.key.iter_mut().zip(target) {
                spring.step(v, AmbientWash::K, dt);
                if plx_machine::motion::report::settled(spring.pos, v, spring.vel) {
                    spring.jump(v);
                }
            }
        });
    }

    /// A page begins to slide away: it keeps the key it stands on.
    fn leave(&mut self) {
        self.leaving = self.key();
    }

    /// The page is gone (or none ever left).
    fn arrived(&mut self) {
        self.leaving = None;
    }

    /// The key the controls of a page are drawn with: the live page follows the eased key, the page
    /// sliding away the one it left with.
    #[cfg(test)]
    fn for_page(&self, live: bool) -> Option<[f32; 3]> {
        if live { self.key() } else { self.leaving.or_else(|| self.key()) }
    }
}

/// **The backdrop shade's ink, eased.** The left/shelf shade and the preview header's
/// gradient are tinted with the displayed film's dominant colour
/// ([`dominant_scrim_ink`]); taken straight from the newly displayed item, that ink
/// recoloured in one frame while the picture under it was still dissolving from the
/// previous film — the whole background flickered on a poster change (owner video,
/// 2026-12-15). The ink now dissolves at the wash's own rate ([`AmbientWash::K`]),
/// in step with the art reveal and the wash, and lands exactly on the target so
/// [`Backdrop::ground_key`] can name the settled picture again. The first reading is
/// taken whole: there is nothing to dissolve from.
struct ShadeInk {
    rgb: [Spring; 3],
    primed: bool,
}

impl ShadeInk {
    fn new() -> Self {
        let ink = theme::scrim(1.0);
        Self { rgb: [Spring::at(ink[0]), Spring::at(ink[1]), Spring::at(ink[2])], primed: false }
    }

    /// The eased ink, opaque: the shade's own field carries the alpha.
    fn ink(&self) -> [f32; 4] {
        [self.rgb[0].pos, self.rgb[1].pos, self.rgb[2].pos, 1.0]
    }

    /// Take `target` whole (the first backdrop, where there is no previous ink).
    fn jump(&mut self, target: [f32; 4]) {
        for (spring, v) in self.rgb.iter_mut().zip(target) {
            spring.jump(v);
        }
        self.primed = true;
    }

    /// Dissolve toward `target` (the first one is taken whole).
    fn step(&mut self, target: [f32; 4], dt: f32) {
        if !self.primed {
            self.jump(target);
            return;
        }
        // decorative, like the wash's own dissolve: must not hold the page-freeze snapshot
        plx_machine::motion::report::decorative(|| {
            for (spring, v) in self.rgb.iter_mut().zip(target) {
                spring.step(v, AmbientWash::K, dt);
                if plx_machine::motion::report::settled(spring.pos, v, spring.vel) {
                    spring.jump(v);
                }
            }
        });
    }

    /// No dissolve in flight (also true before the first reading, when the neutral
    /// ink stands still).
    fn at_rest(&self) -> bool {
        self.rgb.iter().all(|s| s.vel == 0.0)
    }
}

/// The ink a backdrop showing `item` dissolves toward: its dominant colour, or the
/// neutral scrim when it carries no UltraBlur envelope.
fn backdrop_ink_target(item: Option<&PmsMovie>) -> [f32; 4] {
    item.filter(|m| m.has_blur)
        .map_or_else(|| theme::scrim(1.0), |m| dominant_scrim_ink(m.blur))
}

/// **The focus preview's text crossfade.** The preview names the focused card at
/// once, so changing poster used to swap the title, metadata, badges and synopsis
/// in one frame over a backdrop that was still dissolving — and because the ladder
/// re-laid itself per item, the copy shook (owner video, 2026-12-15). The ladder is
/// fixed now ([`hero_ladder`]) and the copy crossfades by ALPHA ONLY, at the same
/// whole-pixel places, with no transform: the previous item fades out from whatever
/// alpha it had reached (so a rapid run of poster changes never pops it back to
/// full), the new one fades in over it. Paint state, not canon, like
/// [`HomeScreen::preview_art`].
struct PreviewFade {
    current: Option<(plx_plex::plex::ServerId, String)>,
    previous: Option<(plx_plex::plex::ServerId, String)>,
    /// The incoming item's alpha, 0..1.
    fade: Spring,
    /// The alpha the outgoing item stood at when it was replaced.
    prev_alpha: f32,
}

impl PreviewFade {
    fn new() -> Self {
        Self { current: None, previous: None, fade: Spring::at(1.0), prev_alpha: 0.0 }
    }

    /// The preview now names `item` (`None` off the shelves). A change from one
    /// card to another starts the crossfade; arriving from nothing, or leaving,
    /// stands whole — the carousel has its own slide.
    fn note(&mut self, item: Option<&PmsMovie>) {
        let identity = item.map(|m| (m.sid, m.rk.clone()));
        if identity == self.current {
            return;
        }
        let standing = self.fade.pos.clamp(0.0, 1.0);
        self.previous = self.current.take();
        self.current = identity;
        if self.previous.is_some() && self.current.is_some() {
            self.prev_alpha = standing;
            self.fade.jump(0.0);
        } else {
            self.previous = None;
            self.prev_alpha = 0.0;
            self.fade.jump(1.0);
        }
    }

    fn step(&mut self, dt: f32) {
        if self.fade.pos == 1.0 && self.fade.vel == 0.0 {
            return;
        }
        self.fade.step(1.0, K_SCALE, dt);
        if self.fade.land(1.0, dt) {
            self.previous = None;
            self.prev_alpha = 0.0;
        }
    }

    /// How `item`'s copy draws: the outgoing identity (if it is still fading) and
    /// the two alphas. An item the fade does not name — a draw before the first
    /// reconcile — stands whole.
    fn alphas(&self, item: &PmsMovie) -> (Option<&(plx_plex::plex::ServerId, String)>, f32, f32) {
        let named = self.current.as_ref().is_some_and(|(sid, rk)| *sid == item.sid && *rk == item.rk);
        if !named || self.previous.is_none() || self.fade.pos >= 1.0 {
            return (None, 0.0, 1.0);
        }
        let t = self.fade.pos.clamp(0.0, 1.0);
        (self.previous.as_ref(), self.prev_alpha * (1.0 - t), t)
    }
}

/// **May the hero row take a fresh ground reading on this draw?** The page must be fully visible
/// (`page_alpha`), and the row of the LIVE page (the incoming one, during a flip) must stand wholly
/// on screen at its drawn place: it is read where it is DRAWN (the sampler is handed the row shifted
/// by the slide's `dx`), so it need not be at rest. It used to wait for rest (`dx` ~ 0), which put
/// the new page's reading after the whole slide and left the controls on the previous page's tint
/// for all of it.
#[cfg(test)]
fn may_read_hero_ground(live: bool, row: Rect, page_alpha: f32) -> bool {
    live && page_alpha >= 0.999 && row.x >= 0.0 && row.x + row.w <= SCR_W
}

struct Backdrop {
    wash: AmbientWash,
    /// The shade/header ink, eased between films ([`ShadeInk`]).
    ink: ShadeInk,
    grid_target: [[f32; 4]; 4],
    art: Spring,
    outgoing_art: Spring,
    tex: (u32, f32, f32),
    outgoing_tex: (u32, f32, f32),
    keyed: Option<(plx_plex::plex::ServerId, String)>,
    /// The art `tex` was resolved from — `(server, path)` of the hero the page names now.
    bound_art: Option<(u16, String)>,
    /// The art that was showing when the billboard's hero was REPLACED rather than flipped to
    /// (the hero left the pool: a finished film, a refetched catalog — `reconcile_carousel`).
    /// It stays up as the `outgoing_*` layer, resolved by its path every frame (a draw probe, so
    /// it keeps its texture), while the new art is fetched and dissolves in over it, and is let go
    /// once that art is up. Without it the replacement re-keyed `art` over nothing: the bare wash,
    /// then the new picture fading in — the owner's "hero reload" (2026-10-16).
    held: Option<(u16, String)>,
    /// The hero art path the page names NOW when that art is wanted on screen and has no texture
    /// yet (`bind` sets it, `draw` counts it — `placeholder.rs`: a count belongs at the DRAW,
    /// never at the resolve, and `prefetch` resolves neighbours it never draws). Empty otherwise.
    pending_art: String,
    /// The tick (ms) of the last direction-key `Repeat` the page saw, `None` once that key is
    /// released. While it is fresh a key is being HELD along the page, and the wash keeps the
    /// colours it has instead of re-keying to every card the focus crosses ([`Self::held`]).
    repeat_ms: Option<u32>,
    /// A shelf card holds focus: the preview backdrop stands wide behind the
    /// sticky header even on the grid page ([`backdrop_art_snap`]).
    preview: bool,
    /// The shelf card the wash last saw focus on, and the tick (ms) it arrived there
    /// ([`Self::dwelled`]). Derived from the draw's own reads; not canon.
    dwell: (Option<(u16, String)>, u32),
}

/// How long after the last direction-key `Repeat` the wash still counts the key as held, for the
/// case where the key-up never arrives (the dropped-key-up net `ui::dispatch` keeps for OK). The
/// panel repeats about every 100 ms, so a live hold refreshes this several times over.
const WASH_REPEAT_GRACE_MS: u32 = 300;

/// How long focus must rest on a shelf card before the wash keys to that card's colours. A run of
/// quick taps (a Down and an Up each, never a `Repeat`) crosses cards whose envelopes are unrelated
/// (blue, purple, green) a few frames apart; keying the wash to each one swings it back and forth,
/// which on the television reads as the background flickering (owner, v0.10.0 rc1). Well under the
/// wash's own half-second dissolve ([`AmbientWash::K`]), so a single press still reads as immediate.
const WASH_DWELL_MS: u32 = 200;

impl Backdrop {
    fn new() -> Self {
        Self {
            wash: AmbientWash::flat(theme::SURFACE_APP),
            ink: ShadeInk::new(),
            grid_target: [theme::SURFACE_APP; 4],
            art: Spring::at(0.0),
            outgoing_art: Spring::at(0.0),
            tex: (0, 0.0, 0.0),
            outgoing_tex: (0, 0.0, 0.0),
            keyed: None,
            bound_art: None,
            held: None,
            pending_art: String::new(),
            repeat_ms: None,
            preview: false,
            dwell: (None, 0),
        }
    }

    /// Read a direction key's edge off the input stream (every key reaches the page, handled or
    /// not): a `Repeat` marks the key as held, an `Up` releases it. A first `Down` marks nothing,
    /// so a single press still re-keys the wash at once.
    fn note_key(&mut self, key: Key, edge: Edge, ms: u32) {
        if !matches!(key, Key::Left | Key::Right | Key::Up | Key::Down) {
            return;
        }
        match edge {
            Edge::Repeat => self.repeat_ms = Some(ms),
            Edge::Up => self.repeat_ms = None,
            Edge::Down => {}
        }
    }

    /// **Has focus rested on `item` for [`WASH_DWELL_MS`]?** Called once a frame with the shelf card
    /// focus is on (`None` off the shelves): a different card restarts the clock.
    fn dwelled(&mut self, item: Option<&PmsMovie>, ms: u32) -> bool {
        let same = match (&self.dwell.0, item) {
            (Some((sid, rk)), Some(m)) => *sid == m.sid.raw() && *rk == m.rk,
            (None, None) => true,
            _ => false,
        };
        if !same {
            self.dwell = (item.map(|m| (m.sid.raw(), m.rk.clone())), ms);
        }
        ms.wrapping_sub(self.dwell.1) >= WASH_DWELL_MS
    }

    /// Is a direction key being held right now? The chrome glass blurs the page under it and
    /// reuses that blur only while the draw arguments beneath it are unchanged; a wash re-keyed
    /// to every card of a held run changes them every frame wherever the wash is not the plain
    /// ground under the band (hero art or a ramp knee under it: about 6 ms of GPU a late frame on
    /// the TV; over a plain wash the glass takes the ease at composite instead,
    /// `backdrop::Ground`). So the wash holds its target for the run and re-keys once the key
    /// rests.
    fn held(&self, ms: u32) -> bool {
        self.repeat_ms.is_some_and(|r| ms.wrapping_sub(r) <= WASH_REPEAT_GRACE_MS)
    }

    /// **Bind both art layers to the heroes the page names NOW**: resolve the selected and the
    /// outgoing backdrop, and re-key the reveal springs when the selection changed. Idempotent —
    /// a second call with the same heroes changes nothing — so it runs twice a frame: from
    /// [`Self::update`] on the `Tick`, and again from `draw_page` immediately before the draw.
    ///
    /// The second call is the correctness half. A MANUAL flip is the hero's at-edge Left/Right,
    /// which the dispatcher re-delivers to the page only once the focus engine reports the edge —
    /// BEHIND the frame's `Tick` (`ui::dispatch`, `Outcome::Edge(EdgeRule::Screen)`). Layers bound
    /// only on the tick were therefore the PREVIOUS pair on the press frame, drawn at the new
    /// pair's slide offsets: the x = 0 slot showed whatever the last tick had called outgoing —
    /// the hero two flips back while the previous slide was still settling, nothing (the bare
    /// wash) on a settled billboard — for exactly one frame (owner report 2026-09-30). The
    /// auto-advance flips inside `tick`, before `update`, and never showed it. Binding at the draw
    /// makes the layers a function of the state the draw reads, whatever event changed it.
    fn bind(
        &mut self,
        hero: Option<&PmsMovie>,
        outgoing: Option<&PmsMovie>,
        selected: Option<&(plx_plex::plex::ServerId, String)>,
        snap: f32,
        preview: bool,
    ) {
        self.preview = preview;
        let snap = backdrop_art_snap(snap, preview);
        let resolve = |h: Option<&PmsMovie>| {
            h.map(|h| plx_ui::widgets::resolve_tex_wh_on(h.sid.raw(), &h.art, 1280, 720, 0))
                .unwrap_or((0, 0.0, 0.0))
        };
        let changed = match (self.keyed.as_ref(), selected) {
            (Some((a, x)), Some((b, y))) => a != b || x != y,
            (None, None) => false,
            _ => true,
        };
        let art_of = |h: Option<&PmsMovie>| h.map(|h| (h.sid.raw(), h.art.clone()));
        if changed {
            // A replacement in place (no slide carries an outgoing hero) holds the picture that was
            // showing beneath the new one; a flip, or a first selection, holds nothing.
            let showing = self.bound_art.take().filter(|_| reveal(self.tex.0, &self.art) > 0.01);
            self.held = showing.filter(|art| {
                outgoing.is_none() && self.keyed.is_some() && Some(art) != art_of(hero).as_ref()
            });
        }
        self.bound_art = art_of(hero);
        if snap < HERO_ART_CULL {
            self.tex = resolve(hero);
            self.outgoing_tex = match (outgoing, self.held.as_ref()) {
                (Some(_), _) | (None, None) => resolve(outgoing),
                (None, Some((sid, art))) => plx_ui::widgets::resolve_tex_wh_on(*sid, art, 1280, 720, 0),
            };
        } else {
            self.tex = (0, 0.0, 0.0);
            self.outgoing_tex = (0, 0.0, 0.0);
        }
        self.pending_art.clear();
        if let Some(h) = hero.filter(|h| snap < HERO_ART_CULL && self.tex.0 == 0 && !h.art.is_empty()) {
            self.pending_art.push_str(&h.art);
        }

        if changed {
            plx_gfx::gfx::control_ground_invalidate();
            self.outgoing_art.jump(self.art.pos);
            // Keep the reveal's velocity: switching again mid-dissolve hands the
            // outgoing layer the motion it already had instead of stopping it dead
            // for a frame (the composite under the partial art still changes — a
            // third layer is what that would take — but nothing freezes).
            self.outgoing_art.vel = self.art.vel;
            // Over held art the new picture dissolves in, resident or not; over nothing it is up
            // at once when it can be.
            self.art.jump(f32::from(self.tex.0 != 0 && self.held.is_none()));
            if self.keyed.is_none() {
                self.wash
                    .jump(wash_corners(hero, self.grid_target, snap));
                self.ink.jump(backdrop_ink_target(hero));
            }
            self.keyed = selected.cloned();
        }
    }

    /// Returns whether focus has dwelled on `grid_item` ([`Self::dwelled`]): the focus preview's
    /// backdrop switch rides the same dwell as the wash, so one clock governs both.
    fn update(
        &mut self,
        hero: Option<&PmsMovie>,
        outgoing: Option<&PmsMovie>,
        grid_item: Option<&PmsMovie>,
        selected: Option<&(plx_plex::plex::ServerId, String)>,
        snap: f32,
        preview: bool,
        dt: f32,
        ms: u32,
    ) -> bool {
        self.bind(hero, outgoing, selected, snap, preview);
        // The shade ink dissolves with the art and the wash, never ahead of them.
        self.ink.step(backdrop_ink_target(hero), dt);
        // decorative hero-art reveal dissolve (same reason as the wash below)
        plx_machine::motion::report::decorative(|| {
            // A layer that has arrived is LANDED on 1.0 (`Spring::land`), as the wash below lands its
            // own springs: `step` parks one ulp short (0.9999998, a velocity of ~7.7e-7) and walks that
            // last ulp seconds later on a jittering frame time, and the art's tint alpha is an argument
            // the chrome glass over the page keys its source on, so each walk re-took it for nothing.
            if self.tex.0 != 0 {
                self.art.step(1.0, AmbientWash::K, dt);
                self.art.land(1.0, dt);
            }
            if self.outgoing_tex.0 != 0 {
                self.outgoing_art.step(1.0, AmbientWash::K, dt);
                self.outgoing_art.land(1.0, dt);
            }
        });
        // The held art is let go once the picture over it is up — or once it is no longer
        // resident, when there is nothing left to hold.
        if self.held.is_some()
            && (reveal(self.tex.0, &self.art) > 0.999
                || (backdrop_art_snap(snap, preview) < HERO_ART_CULL && self.outgoing_tex.0 == 0))
        {
            self.held = None;
            self.outgoing_tex = (0, 0.0, 0.0);
        }
        let dwelled = self.dwelled(grid_item, ms);
        if let Some(item) = grid_item.filter(|m| m.has_blur).filter(|_| dwelled && !self.held(ms)) {
            self.grid_target = AmbientWash::keyed(item.blur, PageGround::CARD_W);
        }
        // decorative colour dissolve under the page — must not hold the page-freeze snapshot
        plx_machine::motion::report::decorative(|| {
            self.wash.step(
                wash_corners(hero, self.grid_target, snap),
                AmbientWash::K,
                dt,
            )
        });
        dwelled
    }

    /// **Draw the page's backdrop: the ground (wash and photograph) and the shared side and shelf
    /// shade over it.** A slide or opaque art draws the shade separately over the art. `rests` is the
    /// page's own statement that the snap dive is over (`HomeScreen::snap` has landed), the one input
    /// the backdrop does not own.
    ///
    /// A backdrop that is not moving is ONE textured quad: [`Self::ground_key`] names the picture
    /// while every spring that eases it has landed, and `Painter::cached_ground` paints it into the
    /// region texture once per name and serves it from there. Home stands parked at the hero while a
    /// Continue Watching card holds focus, so a focus move redraws the shelf over a backdrop that
    /// did not change, and the 2.1M-fragment ground was re-shaded under it on every frame
    /// (TV, 2026-11-09, `grid-pong`: the ground's `grad` + `image` draw classes were 2.6M of the
    /// frame's 9.5M GPU cycles). While anything moves the backdrop has no name and is drawn live,
    /// exactly as before.
    fn draw(
        &self,
        p: Painter,
        env: &Env,
        slide: Option<(f32, f32)>,
        scrim: Option<plx_ui::widgets::WashScrim>,
        rests: bool,
    ) {
        if !self.pending_art.is_empty()
            && (env.hero_a > 0.01 || self.preview)
            && backdrop_art_snap(env.sp, self.preview) < HERO_ART_CULL {
            plx_ui::placeholder::note(p, plx_ui::placeholder::Reason::HomeBackdrop, &self.pending_art);
        }
        // Past the cull the page stands on one flat colour, which the renderer already draws as a
        // clear: nothing to cache, and no ask, so the texture goes back (`gfx::region_frame_end`).
        if backdrop_art_snap(env.sp, self.preview) >= HERO_ART_CULL {
            self.paint(p, env, slide, scrim);
            return;
        }
        p.cached_ground(
            self.ground_key(env, slide, scrim, rests),
            &[self.tex.0, self.outgoing_tex.0],
            Rect::FULL,
            |q| self.paint(q, env, slide, scrim),
        );
    }

    /// **The name of the picture [`Self::paint`] draws**: every input of it that this screen owns, by
    /// value, and `None` while the picture is not settled.
    ///
    /// The inputs are the wash (the exact bits of its twelve springs, [`AmbientWash::paint_bits`]),
    /// both art layers (the texture each resolved to, its decoded size, which sets the cover crop; a
    /// layer's reveal alpha is not an input, because a named layer is at exactly 1.0, below), the
    /// dive (`env.sp`, from which the art's offset and fade and the hero's own alpha follow) and the
    /// shared side and shelf shade over it (`scrim`, by value: its ink and every uniform the shader
    /// is given, [`plx_ui::widgets::WashScrim::paint_bits`]; the shelf ramp rides the first shelf's
    /// live top, so it names where the shelf stands as well as how far the hero has faded). There is
    /// no slide: a slide has no name.
    ///
    /// **The renderer's own state is not read here.** A texture re-specified under the same name is
    /// another picture, and the ground's paths depend on which programs linked; both live in the
    /// renderer, which folds them into this name when the picture is looked up
    /// (`Painter::cached_ground` is handed the texture ids, `gfx::region_ground_key`). A screen's
    /// name holds only what the screen holds.
    ///
    /// **A picture that is moving has no name, rather than a new one every frame.** A key that
    /// changed on every frame of the hero's reveal, a flip or the dive would fill the texture on
    /// every one of them: the same shading as the live draw, plus a full-screen write and a quad
    /// over it, which is dearer than not caching. So the picture is named only once every spring
    /// that eases it has landed on its target (`AmbientWash::at_rest`, which the wash lands on
    /// exactly) and the page says the dive is over (`HomeScreen::dive_rests`: the dive is landed on
    /// its target too); any frame short of that is drawn live and fills nothing. A layer with a
    /// texture has landed when its reveal spring stands at exactly 1.0 with no velocity: `update`
    /// steps every resident layer toward 1.0 and lands it there, and a velocity of 0 alone is not
    /// enough, because `bind` leaves a spring at velocity 0 where it `jump`s (a replacement, at the
    /// draw) and where art that was not resident arrives (parked at 0.0), a frame before `update`
    /// steps it. A layer with no texture draws nothing, so its reveal spring says nothing.
    fn ground_key(
        &self,
        env: &Env,
        slide: Option<(f32, f32)>,
        scrim: Option<plx_ui::widgets::WashScrim>,
        rests: bool,
    ) -> Option<u64> {
        use std::hash::{Hash, Hasher};
        let landed = |tex: (u32, f32, f32), art: &Spring| tex.0 == 0 || (art.pos == 1.0 && art.vel == 0.0);
        if slide.is_some()
            || !rests
            || !self.wash.at_rest()
            // The shade's ink easing between films is part of the picture while the
            // shade is drawn: unnamed (drawn live) until it lands, then its bits
            // ride in the shade's own paint bits below. With no shade drawn the
            // header gradient — which is not in this picture — is the ink's only
            // reader, and the ground keeps its name.
            || (scrim.is_some() && !self.ink.at_rest())
            || !landed(self.tex, &self.art)
            || !landed(self.outgoing_tex, &self.outgoing_art)
        {
            return None;
        }
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.wash.paint_bits().hash(&mut h);
        for (id, w, h_px) in [self.tex, self.outgoing_tex] {
            (id, w.to_bits(), h_px.to_bits()).hash(&mut h);
        }
        (env.sp.to_bits(), env.hero_a.to_bits()).hash(&mut h);
        scrim.map(|s| s.paint_bits()).hash(&mut h);
        Some(h.finish())
    }

    /// The backdrop's primitives, as `draw` hands them to the painter or to the region texture.
    fn paint(
        &self,
        p: Painter,
        env: &Env,
        slide: Option<(f32, f32)>,
        scrim: Option<plx_ui::widgets::WashScrim>,
    ) {
        let sp = backdrop_art_snap(env.sp, self.preview);
        let incoming_a = reveal(self.tex.0, &self.art);
        let outgoing_a = reveal(self.outgoing_tex.0, &self.outgoing_art);
        // Art held beneath a replaced hero (`held`) is the un-sliding outgoing layer: the new art
        // dissolves in over it, so the two cannot ride the ground's single art layer.
        let held = slide.is_none() && self.outgoing_tex.0 != 0;
        let art_a = if held { incoming_a.max(outgoing_a) } else { incoming_a };
        let wash = !wash_hidden(sp, art_a, slide.map(|_| outgoing_a))
            && !self.wash.is_flat(theme::SURFACE_APP, AmbientWash::FLAT_EPS);
        let art_in_ground = wash && slide.is_none() && !held && sp < HERO_ART_CULL;
        // Once the hero is culled the grid stands on a flat wash alone.
        let ink_in_ground = wash
            && if sp >= HERO_ART_CULL {
                self.wash.draw_flat_ground(p, Rect::FULL);
                false
            } else {
                self.wash.draw_ground(
                    p,
                    Rect::FULL,
                    art_in_ground.then(|| hero_art(self.tex, sp, incoming_a)),
                    // the fade and the shade ride the ground only when the ground carries the art
                    // too: layers painted over it (a slide's two, the held art under a replacement)
                    // would cover them
                    None,
                    scrim.filter(|_| art_in_ground),
                )
            };

        if !art_in_ground && sp < HERO_ART_CULL {
            if let Some((out_x, in_x)) = slide {
                backdrop_art(p, self.outgoing_tex, sp, out_x, outgoing_a);
                backdrop_art(p, self.tex, sp, in_x, incoming_a);
            } else {
                if held {
                    backdrop_art(p, self.outgoing_tex, sp, 0.0, outgoing_a);
                }
                backdrop_art(p, self.tex, sp, 0.0, incoming_a);
            }
        }
        if !ink_in_ground {
            if let Some(scrim) = scrim {
                plx_ui::widgets::scrim_layer(p, scrim);
            }
        }
    }
}

/// [`HomeScreen::carousel_anchor`]: the billboard hero's index in the pool and, for an episode, its
/// show on its server.
#[derive(Clone, PartialEq, Debug)]
struct CarouselAnchor {
    index: usize,
    show: Option<(plx_plex::plex::ServerId, String)>,
}

/// A card named by borrowed parts, so a lookup in the key table clones nothing.
#[derive(Clone, Copy)]
enum ItemRef<'a> {
    Item { sid: plx_plex::plex::ServerId, rk: &'a str },
    Slot { generation: u32, ordinal: u32 },
}

/// One hub's entries in the key table: positions in `HomeScreen::items`.
#[derive(Default)]
struct HubKeys {
    by_rk: HashMap<Arc<str>, Vec<(plx_plex::plex::ServerId, usize)>>,
    slots: HashMap<(u32, u32), usize>,
}

impl HubKeys {
    fn is_empty(&self) -> bool {
        self.by_rk.is_empty() && self.slots.is_empty()
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.by_rk.values().map(Vec::len).sum::<usize>() + self.slots.len()
    }
}

pub struct HomeScreen {
    deck_press: plx_plex::plex::session::DeckPress,
    /// Derived from the retained frame inputs before layout; labels and geometry share it.
    caption_policy: plx_ui::caption_policy::CaptionPolicy,
    entry: EntryId,
    instance: InstanceId,

    groups: Vec<HomeGroupKey>,
    /// Shared with `memory()`: an unchanged republication leaves it shared, and only a real
    /// write (a new key, a moved card, a prune) copies it. Mutate through `Arc::make_mut`.
    items: Arc<Vec<HomeItemKey>>,
    next_group: u32,
    next_elem: u32,
    rows: Vec<HubProjection>,
    /// `elem` -> `(row, col)` for every card in `rows`, so [`HomeScreen::locate`] is a lookup
    /// rather than a scan of every row. Derived in `sync_catalog`; not canon.
    elem_at: HashMap<u32, (u32, u32)>,
    /// `items` / `groups` looked up by identity, so keying a card is a hash probe rather than a
    /// scan of the whole table. Positions into the two `Vec`s; kept in step by `push_item` /
    /// `push_group`, the only places either grows, and followed IN PLACE when a prune compacts the
    /// tables (`registry::Compaction`: no key is cloned or re-hashed for the entries that stay).
    /// `rebuild_indexes` rebuilds both whole, for the rare edit that rewrites identities in place.
    /// Derived, not canon.
    item_index: HashMap<HomeHubIdentity, HubKeys>,
    group_index: HashMap<HomeHubIdentity, usize>,
    projected_generation: Option<u32>,
    /// Extra non-catalog shelf revision projected alongside `projected_generation` (`None`: not yet
    /// projected; `Some(rev)`: `HubsView::view_key().extra`). Kept alongside `projected_generation`
    /// so [`SHAPE`] and session replay layouts remain unchanged.
    projected_extra: Option<Option<u32>>,
    /// Monotonic counter incremented on every projection in [`Self::sync_catalog`], letting
    /// [`CardSource::revision`] distinguish projections where only `projected_extra` moved.
    projection_epoch: u64,
    /// The Continue Watching row's cards by element as the latest projection showed them (an
    /// `Arc` clone each, not the catalog), so the NEXT publication can fade out the ones it
    /// removes. Not canon.
    cw_cards: HashMap<u32, Arc<PmsMovie>>,
    /// The server offset of the window `cw_cards` was taken from: a rebind (`rebind_shows`) is a
    /// replacement inside one window, never a window that slid. Not canon.
    cw_offset: usize,
    /// Where the billboard's hero stood in the pool the page last projected, and its show — what
    /// [`HomeScreen::reconcile_carousel`] hands the billboard to when that hero leaves the pool.
    /// A note about the previous projection (as `cw_cards` is). Not canon.
    carousel_anchor: Option<CarouselAnchor>,
    /// Elements `rebind_shows` / `adopt_shows` handed on to the card that replaced their episode.
    /// The one reason a restored key may find its element already held (`restore`), spent there.
    /// Not canon.
    rebound: HashSet<u32>,
    /// The cards the Continue Watching row removed, by [`ui_cards::elem_key`], kept while its
    /// landing is pending (a later publication adds to them and cannot change one) and let go
    /// once nothing fades. Not canon.
    ghost_cards: HashMap<u64, (u32, Arc<PmsMovie>)>,
    restored_scroll: Vec<(u32, f32)>,
    restore_reveal: bool,
    /// The rows held in the store (`HubsCmd::Hold`): the command goes out only when the rows in
    /// view outgrow the band last sent (`ui_cards::HoldBand`). Derived from what is on screen; not
    /// canon.
    hold: ui_cards::HoldBand,
    /// Keys that have left the page since the key table was last swept (`prune_keys`). Derived; not
    /// canon.
    since_prune: usize,
    /// What the syncs have cost, counted so the tests can pin the cost to the CHANGE and not to the
    /// catalog. Not canon.
    #[cfg(test)]
    cost: SyncCost,

    /// Selected hero ITEM identity. It is data, not focus.
    carousel: Option<(plx_plex::plex::ServerId, String)>,
    outgoing: Option<(plx_plex::plex::ServerId, String)>,
    hero_flip_cd: f32,
    hero_slide: Spring,
    hero_dir: f32,
    /// Seconds until the carousel auto-advances, hashed as logical state (`SHAPE`'s
    /// `hero_auto:f32`). Deliberately still a raw per-frame decrement (phase 12 D4 did NOT move
    /// this onto `motion::Ramp`): it is hashed across three committed replay fixtures, and a
    /// `Ramp`'s absolute-`Tick.ms` math computes the same real quantity through a different float
    /// operation sequence that measurably diverges the hash. `tick`'s own comment explains why
    /// the timer deliberately reports no `Motion` while it counts.
    hero_auto: f32,
    /// The countdown above counts only while the page stands at the hero and no shelf holds focus
    /// ([`HomeScreen::row_holds_focus`]); `HomeCmd::PinHero` holds the billboard: the countdown above stops for the life of the page.
    /// A screenshot pin only, never set by the product, and not logical state (no replay sets it).
    hero_pinned: bool,
    /// The container says this page is covered. For modals, `Navigation` emits `Cover` for the
    /// first presentation and `Uncover` only when the last surface is dismissed, independent of
    /// whether that surface's host-update policy is Live or Frozen.
    covered: bool,

    snap_target: f32,
    /// **The page is where the pointer put it, not where focus would rest it.** Set by a wheel (the
    /// pointer's edge glide, `app::input::EdgeScroll`) and by a hover, which moves focus but never
    /// the page; cleared by a key's move and by a click, which bring the page back to the focused
    /// shelf. While set, the tick does not pull `grid.scroll_target` to the focused row.
    free: bool,
    /// **A click that only brings a card into view.** A click on a shelf card the screen shows only
    /// part of (the shelf peeking under the hero, a shelf cut by the bottom edge) scrolls the page to
    /// it and does not open it: its press is dropped when it commits. Cleared by any key.
    reveal_press: Option<u32>,
    /// Stable element still visible while the engine has already crossed the hero/grid door.
    /// This is a press landing policy, not current focus, and retires at the visual midpoint.
    /// It exists for a hand on the remote: a `By::Script` arrival (a by-id press, which names its
    /// element) clears it, and while it holds, the focused element's `a11y` is not loaded
    /// (`Self::a11y`), so a by-id press of it is refused as `unloaded` until the picture catches up.
    visible_activation: Option<u32>,
    cta_available: bool,
    strip_chosen: bool,
    snap: Spring,
    status_ms: f32,
    /// The plaintext-only server the failure read-out speaks about, when discovery offers the
    /// question for one (`plex::grant::offers`) — not logical state: it is the grant table's.
    plaintext: OfferWatch,
    /// Why key mode cannot help (`net::keypin::blocked`), held between ticks so a frame's draw and
    /// its hit rects read ONE value — the reason line moves the action row.
    clock: ClockWatch,
    /// The question, asked from the read-out's *Connect*.
    plaintext_alert: PlaintextAlert,
    /// "Thoát ứng dụng?" — Hủy seated first, Thoát ends the process.
    exit_prompt: DecisionPrompt,
    /// Focus to restore when the exit question is cancelled.
    exit_return: Option<u32>,
    hero_pop: CtlPop<HERO_NBTN>,
    /// The bookmark disc's membership, flip and the title it belongs to: input state fed by the
    /// application, never hashed (Detail's disc is the same).
    disc: HeroDisc,
    /// The standing "Hold OK for options" capsule and its dwell/life schedule — a timer advanced by
    /// `Tick`, not logical state (it is not in `SHAPE`, the way `status_ms` is not).
    hold_hint: HoldHint,
    /// The ground the hero's controls are keyed to, eased ([`HeroTint`]): paint state, not canon.
    tint: HeroTint,
    /// **The focus preview's backdrop identity**: the shelf card whose art the hero area shows
    /// while focus rests on a shelf (the preview text itself is read straight from focus, so it
    /// answers at once; the art follows only after the wash dwell, [`Backdrop::dwelled`], so a
    /// held key crossing cards does not re-key the backdrop on every card). `None` while the
    /// carousel's own hero is the backdrop. Paint state, not canon: the carousel selection
    /// (`carousel`) never moves for a preview, so focus returning to the hero restores it whole.
    preview_art: Option<(plx_plex::plex::ServerId, String)>,
    /// The header's standing title: the last shelf card focus rested on. The
    /// header copy, the Play button and (once dwelled) the backdrop name it
    /// while focus is on Play or the strip, so leaving a poster never swaps
    /// the header back to an earlier one. Paint/input state, not canon.
    header_item: Option<(plx_plex::plex::ServerId, String)>,
    /// Whether that card stands in the Continue Watching row: the Play
    /// button stands only there (owner, 2026-12-15), never on rows below.
    header_in_deck: bool,
    /// The card Down from Play returns to: the one focus left for Play (or
    /// last rested on). Not canon, like `header_item`.
    play_return: Option<u32>,
    /// The preview copy's crossfade between cards ([`PreviewFade`]): paint state, not canon.
    preview_fade: PreviewFade,
    backdrop: Backdrop,
    grid: Grid,
    /// Wall-clock airing phase stamp of the Home Recent channels row (`0` when absent or without wall time); paint/input reason, not canon.
    live_clock_stamp: u64,
}

impl HomeScreen {
    pub fn new(entry: EntryId, id: InstanceId) -> Self {
        Self {
            entry,
            instance: id,
            deck_press: plx_plex::plex::session::DeckPress::Details,
            caption_policy: crate::registry::caption_policy_of(plx_plex::plex::session::UnderPosters::DEFAULT),
            groups: Vec::new(),
            items: Arc::default(),
            next_group: FIRST_HUB_GROUP,
            next_elem: FIRST_ITEM_ELEM,
            rows: Vec::new(),
            elem_at: HashMap::new(),
            item_index: HashMap::new(),
            group_index: HashMap::new(),
            projected_generation: None,
            projected_extra: None,
            projection_epoch: 0,
            cw_cards: HashMap::new(),
            cw_offset: 0,
            rebound: HashSet::new(),
            ghost_cards: HashMap::new(),
            restored_scroll: Vec::new(),
            restore_reveal: false,
            hold: ui_cards::HoldBand::default(),
            since_prune: 0,
            #[cfg(test)]
            cost: SyncCost::default(),
            carousel: None,
            carousel_anchor: None,
            outgoing: None,
            hero_flip_cd: 0.0,
            hero_slide: Spring::at(1.0),
            hero_dir: 1.0,
            hero_auto: HERO_AUTO_S,
            hero_pinned: false,
            covered: false,
            snap_target: 1.0,
            free: false,
            reveal_press: None,
            visible_activation: None,
            cta_available: false,
            strip_chosen: false,
            snap: Spring::at(1.0),
            status_ms: 0.0,
            plaintext: OfferWatch::default(),
            clock: ClockWatch::default(),
            plaintext_alert: PlaintextAlert::new(PLAINTEXT_GROUP, PLAINTEXT_CANCEL_ELEM, PLAINTEXT_CONNECT_ELEM),
            exit_prompt: DecisionPrompt::new(EXIT_GROUP, EXIT_CANCEL_ELEM, EXIT_AFFIRM_ELEM, c"Hủy", c"Thoát"),
            exit_return: None,
            hero_pop: CtlPop::new(),
            disc: HeroDisc::default(),
            hold_hint: HoldHint::new(),
            tint: HeroTint::default(),
            preview_art: None,
            header_item: None,
            header_in_deck: false,
            play_return: None,
            preview_fade: PreviewFade::new(),
            backdrop: Backdrop::new(),
            grid: Grid::new(),
            live_clock_stamp: 0,
        }
    }

    pub fn restore(&mut self, memory: &HomeMemory) {
        let mut taken_groups: HashSet<u32> = self.groups.iter().map(|k| k.group).collect();
        for saved in &memory.groups {
            if self.find_group(&saved.identity).is_none() {
                assert!(taken_groups.insert(saved.group), "restored Home group collision");
                self.push_group(saved.clone());
            }
        }
        let mut taken_elems: HashSet<u32> = self.items.iter().map(|k| k.elem).collect();
        for saved in memory.items.iter() {
            if let Some(index) = self.find_item(&saved.identity) {
                let existing = &self.items[index];
                if (existing.last_row, existing.last_col) != (saved.last_row, saved.last_col) {
                    let existing = &mut Arc::make_mut(&mut self.items)[index];
                    existing.last_row = saved.last_row;
                    existing.last_col = saved.last_col;
                }
            } else {
                if taken_elems.insert(saved.elem) {
                    self.push_item(saved.clone());
                } else if !self.rebound.contains(&saved.elem) {
                    // Not one a rebind handed on: the number is held by a fresh key for another
                    // card (this page numbered its cards from the current catalog, and the
                    // remembered number belongs to a card that has since left). The remembered
                    // cursor recovers through `reconcile`; the key itself is not kept.
                    plx_base::eventlog::log(&format!(
                        "home: restored element {} is held by another card; its key is dropped", saved.elem));
                }
            }
        }
        self.rebound.clear();
        self.next_group = self.next_group.max(memory.next_group).max(FIRST_HUB_GROUP);
        self.next_elem = self.next_elem.max(memory.next_elem).max(FIRST_ITEM_ELEM);
        self.carousel = memory.carousel.clone();
        self.strip_chosen = memory.strip_chosen;
        self.grid.scroll_y.jump(memory.scroll_y);
        self.grid.scroll_target = memory.scroll_y;
        self.restored_scroll = memory.row_scroll.clone();
        self.restore_reveal = true;
        // The saved places overwrote the ones the fresh page's keys remember, and `adopt_shows`
        // may have handed elements on: every row is projected again from the table as it stands.
        self.invalidate_projection();
    }

    /// Make the next [`sync_catalog`](Self::sync_catalog) project EVERY row again, whatever the
    /// publication holds. A row whose identity and cards are unchanged is otherwise kept whole,
    /// and a key table edited from outside a projection (a restore, an adopted show) would then
    /// disagree with the rows kept over it: a tile listing an element that now names another
    /// card, a key remembering the place of the instance it came from.
    fn projected_tuple(&self) -> (Option<u32>, Option<Option<u32>>) {
        (self.projected_generation, self.projected_extra)
    }

    fn is_projected(&self, key: HubsViewKey) -> bool {
        self.projected_generation == Some(key.catalog.raw()) && self.projected_extra == Some(key.extra)
    }

    fn invalidate_projection(&mut self) {
        self.projected_generation = None;
        self.projected_extra = None;
        for row in &mut self.rows {
            row.stale = true;
        }
    }

    fn hub_identity(view: HubsView<'_>, row: usize, hub: HubRef<'_>) -> HomeHubIdentity {
        match hub.identity {
            Some(HubIdentity::ContinueWatching) => HomeHubIdentity::ContinueWatching,
            Some(HubIdentity::Identifier { sid, id, key }) => HomeHubIdentity::Identifier {
                sid,
                id: id.into(),
                key: key.into(),
            },
            Some(HubIdentity::Key { sid, key }) => HomeHubIdentity::Key {
                sid,
                key: key.into(),
            },
            None => HomeHubIdentity::Ephemeral {
                generation: view.catalog_generation().raw(),
                ordinal: row as u32,
            },
        }
    }

    fn find_group(&self, identity: &HomeHubIdentity) -> Option<usize> {
        self.group_index.get(identity).copied()
    }

    fn push_group(&mut self, key: HomeGroupKey) {
        #[cfg(test)]
        { self.cost.index_inserts += 1; }
        Self::index_group(&mut self.group_index, &key, self.groups.len());
        self.groups.push(key);
    }

    /// First wins, as the scan this replaced did.
    fn index_group(index: &mut HashMap<HomeHubIdentity, usize>, key: &HomeGroupKey, at: usize) {
        index.entry(key.identity.clone()).or_insert(at);
    }

    fn group_for(&mut self, identity: &HomeHubIdentity) -> GroupId {
        if let Some(index) = self.find_group(identity) {
            return GroupId(self.groups[index].group);
        }
        let group = self.next_group.max(FIRST_HUB_GROUP);
        self.next_group = group
            .checked_add(1)
            .expect("Home group-key space exhausted");
        assert!(group < SEEMORE_BASE, "Home groups overlap the linked headings and see-more tiles");
        self.push_group(HomeGroupKey {
            identity: identity.clone(),
            group,
        });
        GroupId(group)
    }

    /// Where `identity` sits in `items`. A probe by borrowed parts: no `String` is cloned.
    fn find_item(&self, identity: &HomeItemIdentity) -> Option<usize> {
        match identity {
            HomeItemIdentity::Item { hub, sid, rk } => self.item_slot(hub, ItemRef::Item { sid: *sid, rk }),
            HomeItemIdentity::Slot { hub, generation, ordinal } => {
                self.item_slot(hub, ItemRef::Slot { generation: *generation, ordinal: *ordinal })
            }
        }
    }

    fn item_slot(&self, hub: &HomeHubIdentity, item: ItemRef<'_>) -> Option<usize> {
        let keys = self.item_index.get(hub)?;
        match item {
            ItemRef::Item { sid, rk } => keys.by_rk.get(rk)?.iter().find(|(s, _)| *s == sid).map(|&(_, i)| i),
            ItemRef::Slot { generation, ordinal } => keys.slots.get(&(generation, ordinal)).copied(),
        }
    }

    fn push_item(&mut self, key: HomeItemKey) {
        #[cfg(test)]
        { self.cost.index_inserts += 1; }
        Self::index_item(&mut self.item_index, &key, self.items.len());
        Arc::make_mut(&mut self.items).push(key);
    }

    /// First wins, as the scan this replaced did.
    fn index_item(index: &mut HashMap<HomeHubIdentity, HubKeys>, key: &HomeItemKey, at: usize) {
        match &key.identity {
            HomeItemIdentity::Item { hub, sid, rk } => {
                let sids = index.entry(hub.clone()).or_default().by_rk.entry(rk.clone()).or_default();
                if !sids.iter().any(|(s, _)| s == sid) {
                    sids.push((*sid, at));
                }
            }
            HomeItemIdentity::Slot { hub, generation, ordinal } => {
                index.entry(hub.clone()).or_default().slots.entry((*generation, *ordinal)).or_insert(at);
            }
        }
    }

    /// Both indexes from the tables, after an edit that rewrote identities in place (a rebind of a
    /// finished episode's key). A prune does not come here: it follows the positions it moved.
    fn rebuild_indexes(&mut self) {
        #[cfg(test)]
        { self.cost.index_rebuilds += 1; self.cost.index_inserts += self.items.len() + self.groups.len(); }
        self.item_index.clear();
        self.group_index.clear();
        for (at, key) in self.items.iter().enumerate() {
            Self::index_item(&mut self.item_index, key, at);
        }
        for (at, key) in self.groups.iter().enumerate() {
            Self::index_group(&mut self.group_index, key, at);
        }
    }

    /// The position of `item`'s key, minting one if the card has none.
    fn item_registration(&mut self, hub: &HomeHubIdentity, item: ItemRef<'_>) -> usize {
        if let Some(index) = self.item_slot(hub, item) {
            return index;
        }
        let elem = self.next_elem.max(FIRST_ITEM_ELEM);
        self.next_elem = elem
            .checked_add(1)
            .expect("Home element-key space exhausted");
        assert!(elem < SEEMORE_BASE, "Home elements overlap the linked headings and see-more tiles");
        let identity = match item {
            ItemRef::Item { sid, rk } => HomeItemIdentity::Item { hub: hub.clone(), sid, rk: rk.into() },
            ItemRef::Slot { generation, ordinal } => HomeItemIdentity::Slot { hub: hub.clone(), generation, ordinal },
        };
        self.push_item(HomeItemKey { identity, elem, last_row: 0, last_col: 0 });
        self.items.len() - 1
    }

    /// Record where `index`'s card sits and return its elem. The table is written only when the
    /// slot moved, so an unchanged republication leaves it shared with `memory()`.
    fn place_item(&mut self, index: usize, row: u32, col: u32) -> u32 {
        let key = &self.items[index];
        if (key.last_row, key.last_col) != (row, col) {
            let key = &mut Arc::make_mut(&mut self.items)[index];
            key.last_row = row;
            key.last_col = col;
        }
        self.items[index].elem
    }

    #[cfg(test)]
    fn elem_for(&mut self, identity: HomeItemIdentity) -> u32 {
        let (hub, item) = match &identity {
            HomeItemIdentity::Item { hub, sid, rk } => (hub, ItemRef::Item { sid: *sid, rk }),
            HomeItemIdentity::Slot { hub, generation, ordinal } => {
                (hub, ItemRef::Slot { generation: *generation, ordinal: *ordinal })
            }
        };
        let index = self.item_registration(hub, item);
        self.items[index].elem
    }

    /// [`sync_catalog`](Self::sync_catalog), reporting whether the catalog it projects changed (a
    /// new generation). A page that comes back from under a cover raises damage on this and on a
    /// moved caption policy (`step`'s head), and on nothing else.
    fn sync_catalog_changed<H: HomeLike>(&mut self, cx: &Cx<'_, H>) -> bool {
        let projected = self.projected_tuple();
        self.sync_catalog(cx);
        self.projected_tuple() != projected
    }

    /// Project the published catalog onto the page's rows, keys and shelves. **The cost follows the
    /// change, not the catalog**: the ring moves a row on or off its cards on every press of a long
    /// page, and a row whose identity, title and cards (or descriptor size) are the ones it was
    /// projected from keeps its projection, its shelf and its entries in `elem_at` untouched, so a
    /// landing that changes two of 170 rows registers and maps two rows. A row inserted or removed
    /// above the rest moves them, and then every row from there on is projected again (`last_row`
    /// is where a card's key remembers it sat).
    fn sync_catalog<H: HomeLike>(&mut self, cx: &Cx<'_, H>) {
        self.caption_policy = crate::registry::captions::policy_for(H::screen_inputs(cx));
        let view = H::hubs(cx);
        let view_key = view.view_key();
        if self.is_projected(view_key) {
            return;
        }
        let catalog_gen = view_key.catalog.raw();
        let mut rows = Vec::with_capacity(view.hub_count());
        // Where a row was, by identity: at the same position first (the ring changes a row's
        // cards, not its place), then by the map of the old rows. The matching is the registry's,
        // shared with the Library's Recommended page.
        let mut seats: RowSeats<HubProjection, HomeHubIdentity> =
            RowSeats::new(std::mem::take(&mut self.rows), view.hub_count());
        for row in 0..view.hub_count() {
            let Some(hub) = view.hub(row) else { continue };
            let placeholders = !hub.items.is_empty() && hub.items.len() <= MAX_ITEMS && hub.items.iter().all(|item| item.rk.is_empty());
            let same_place = hub.identity.is_some()
                && seats.at(row).is_some_and(|old| old.identity.borrowed() == hub.identity);
            // A descriptor that is still a descriptor of the same size keeps the slots it has: its
            // cards are nowhere on screen or near it, so a ring move costs nothing per such row.
            // A row of cards keeps them while they are the same cards.
            if same_place && seats.at(row).is_some_and(|old|
                !old.stale && old.placeholders == placeholders && old.title == hub.title
                    && if placeholders {
                        old.elems.len() == hub.items.len()
                    } else {
                        old.cards.len() == hub.items.len().min(MAX_ITEMS)
                            && old.cards.iter().zip(hub.items).all(|(a, b)| Arc::ptr_eq(a, b))
                    }) {
                rows.push(seats.keep(row));
                continue;
            }
            let identity = Self::hub_identity(view, row, hub);
            let old_index = seats.locate(row, same_place, hub.identity.is_some().then_some(&identity),
                |old| old.identity.clone());
            let group = self.group_for(&identity);
            if identity == HomeHubIdentity::ContinueWatching && !placeholders {
                let old = old_index.and_then(|at| seats.at(at));
                self.rebind_shows(&identity, hub.items, hub.offset, old);
            }
            let reused = placeholders.then(|| old_index.and_then(|at| seats.at(at)))
                .flatten().filter(|old| !old.stale && old.placeholders && old.elems.len() == hub.items.len()).map(|old| old.elems.clone());
            let elems = match reused {
                Some(elems) => elems,
                None => {
                    let mut elems = Vec::with_capacity(hub.items.len().min(MAX_ITEMS));
                    for (col, item) in hub.items.iter().take(MAX_ITEMS).enumerate() {
                        let item_ref = if item.rk.is_empty() {
                            ItemRef::Slot { generation: catalog_gen, ordinal: col as u32 }
                        } else {
                            ItemRef::Item { sid: item.sid, rk: &item.rk }
                        };
                        let index = self.item_registration(&identity, item_ref);
                        elems.push(self.place_item(index, row as u32, col as u32));
                    }
                    elems
                }
            };
            // The publishing section, for an identifier whose own section segment does not parse:
            // a hub lists one section's items.
            let link = match hub.identity {
                Some(HubIdentity::Identifier { sid, id, key }) =>
                    plx_plex::plex::collections::promoted_collection_link(
                        sid, id, key, hub.title, hub.items.first().map_or(0, |item| item.sec)),
                _ => None,
            };
            let see_more = see_more_dest(&hub, link.as_ref(), placeholders);
            seats.rebuilt(old_index);
            rows.push(HubProjection {
                identity,
                group,
                elems,
                placeholders,
                link,
                see_more,
                title: hub.title.to_owned(),
                cards: if placeholders { Vec::new() } else { hub.items.iter().take(MAX_ITEMS).cloned().collect() },
                stale: false,
            });
        }
        // `unclaimed` is the old rows that were not kept whole, by position, for the element map.
        // `same_rows`: every row is the old row at its own position, so nothing moved, the shelves
        // stand and the element map is patched for the rows projected again.
        let RowDiff { same_rows, matched, rebuilt: reprojected, unclaimed: left } = seats.finish();
        if !same_rows {
            let mut old_shelves: Vec<Option<Shelf>> = std::mem::take(&mut self.grid.shelves).into_iter().map(Some).collect();
            self.grid.shelves = Vec::with_capacity(rows.len());
            for (row, projection) in rows.iter().enumerate() {
                // a shelf stays with its identity, wherever the row went
                let kept = matched[row].and_then(|old| old_shelves.get_mut(old)?.take());
                let shelf = kept.unwrap_or_else(|| Shelf::new(self.entry, *style_of(&projection.identity)).cull_margin(GLOW_PAD)
                    .animate_landings(projection.identity == HomeHubIdentity::ContinueWatching));
                self.grid.shelves.push(shelf);
            }
        }
        if !self.restored_scroll.is_empty() {
            for (row, projection) in rows.iter().enumerate() {
                if let Some(&(_, scroll)) = self.restored_scroll.iter().find(|(group, _)| *group == projection.group.0) {
                    self.grid.shelves[row].restore_scroll(scroll, projection.row_len());
                }
            }
        }
        debug_assert_eq!(self.grid.shelves.len(), rows.len());
        // A fresh shelf rests at `base_y = 0`, and this runs on events (`Mount`, `StoreChanged`,
        // `Uncover`) as well as on the `Tick` whose `update_grid` lays the grid out. A frame drawn
        // between the two showed the new rows at the top of the screen, over the billboard.
        self.layout_grid_of(&rows);
        let mut removed: HashSet<u32> = HashSet::new();
        // The patch is exact while every row is its own hub. A publication can carry one hub twice
        // (the store does not dedupe `(hubIdentifier, key)`): the two rows share their keys, the map
        // keeps the first row's place for a shared element, and a first row that changed while the
        // second was kept would take the element away from the second. Two rows of one group are
        // that case, and it maps the page again (a pass over the groups, no hashing of identities).
        if same_rows && (reprojected.is_empty() || Self::groups_are_distinct(&rows)) {
            // the changed rows only: forget what each held, map what it holds now
            for &row in &reprojected {
                if let Ok(found) = left.binary_search_by_key(&row, |(at, _)| *at) {
                    let old = &left[found].1;
                    for &elem in &old.elems {
                        if self.elem_at.get(&elem).is_some_and(|&(r, _)| r as usize == row) {
                            self.elem_at.remove(&elem);
                            removed.insert(elem);
                        }
                    }
                }
            }
            for &row in &reprojected {
                for (col, &elem) in rows[row].elems.iter().enumerate() {
                    // First row wins, as the scan this replaces did.
                    #[cfg(test)]
                    { self.cost.elem_at_writes += 1; }
                    self.elem_at.entry(elem).or_insert((row as u32, col as u32));
                }
            }
            removed.retain(|elem| !self.elem_at.contains_key(elem));
        } else {
            let was = std::mem::take(&mut self.elem_at);
            for (row, hub) in rows.iter().enumerate() {
                for (col, &elem) in hub.elems.iter().enumerate() {
                    #[cfg(test)]
                    { self.cost.elem_at_writes += 1; }
                    self.elem_at.entry(elem).or_insert((row as u32, col as u32));
                }
            }
            removed.extend(was.keys().filter(|elem| !self.elem_at.contains_key(elem)));
        }
        self.rows = rows;
        self.restored_scroll.retain(|(group, _)| {
            view.state != plx_data::pms::HubState::Ready
                && !self.rows.iter().any(|row| row.group.0 == *group)
        });
        self.projected_generation = Some(catalog_gen);
        self.projected_extra = Some(view_key.extra);
        self.projection_epoch = self.projection_epoch.wrapping_add(1).max(1);
        self.stash_removed_continue_watching(view);
        self.prune_keys(&removed, catalog_gen, cx.focus.current.map(|key| key.elem), &cx.focus.remembered);
        self.reconcile_carousel(view);
    }

    /// Whether every row has a group of its own, which is to say every row is its own hub.
    fn groups_are_distinct(rows: &[HubProjection]) -> bool {
        let mut seen: HashSet<u32> = HashSet::with_capacity(rows.len());
        rows.iter().all(|row| seen.insert(row.group.0))
    }

    /// **Focus follows the show** (layer-1 view state, 3g). A show's Continue Watching tile is its
    /// episode, so when the episode is watched the server answers with the NEXT one under another
    /// rating key, and the key table would mint a new element for it: the old element leaves the
    /// page, focus clamps off it with a `FocusMoved`, and the row plays a remove and an insert for
    /// what the viewer sees as the same tile changing its art. Here the old element is INHERITED
    /// instead: a card of the previous projection that this window no longer holds hands its key
    /// to a card this window adds for the same show on the same server, so the element, the focus
    /// on it and its remembered cursor are all unchanged and only the art differs.
    ///
    /// Narrow on purpose. Only the Continue Watching row (the one that animates its landings);
    /// only episodes of a show (a movie has no show, so it keeps the clamp); the match includes
    /// the server (the same rating key and the same show on a friend's server are different
    /// cards); a card that is already keyed does not inherit (it is not new); one old key goes to
    /// one new card, pairs taken in column order (two tiles of one show); and never across a
    /// window that slid (`offset`), where a card leaving is paging, not a replacement.
    fn rebind_shows(
        &mut self,
        hub: &HomeHubIdentity,
        items: &[Arc<PmsMovie>],
        offset: usize,
        old: Option<&HubProjection>,
    ) {
        let Some(old) = old else { return };
        if self.cw_cards.is_empty() || self.cw_offset != offset {
            return;
        }
        let items = &items[..items.len().min(MAX_ITEMS)];
        let held: HashSet<(plx_plex::plex::ServerId, &str)> =
            items.iter().filter(|item| !item.rk.is_empty()).map(|item| (item.sid, item.rk.as_str())).collect();
        // Cards the previous projection showed that this window does not hold, in column order.
        let mut gone: Vec<(u32, &PmsMovie)> = old.elems.iter()
            .filter_map(|elem| Some((*elem, &**self.cw_cards.get(elem)?)))
            .filter(|(_, card)| show_of(card).is_some() && !held.contains(&(card.sid, card.rk.as_str())))
            .collect();
        let mut inherited: Vec<(u32, plx_plex::plex::ServerId, String)> = Vec::new();
        for item in items {
            let Some(show) = show_of(item) else { continue };
            if item.rk.is_empty() || self.item_slot(hub, ItemRef::Item { sid: item.sid, rk: &item.rk }).is_some() {
                continue;
            }
            let Some(at) = gone.iter().position(|(_, card)| card.sid == item.sid && show_of(card) == Some(show)) else { continue };
            let (elem, _) = gone.remove(at);
            inherited.push((elem, item.sid, item.rk.clone()));
        }
        if inherited.is_empty() {
            return;
        }
        let keys = Arc::make_mut(&mut self.items);
        for (elem, sid, rk) in inherited {
            if let Some(key) = keys.iter_mut().find(|key| key.elem == elem) {
                key.identity = HomeItemIdentity::Item { hub: hub.clone(), sid, rk: rk.into() };
                self.rebound.insert(elem);
            }
        }
        self.rebuild_indexes();
    }

    /// **The finished episode's focus goes to the show's next episode when it is already in the
    /// row** (owner rule: "the next-episode tile, else the same index"). A tile the row removed
    /// (a ghost while its landing plays) names an episode; if the Continue Watching row holds
    /// another card of the same show on the same server, that tile is where focus goes.
    /// `rebind_shows` covers the other case, where the next episode is new and inherits the element.
    fn next_episode_of(&self, gone: u32) -> Option<u32> {
        let (_, card) = self.ghost_cards.values().find(|(elem, ..)| *elem == gone)?;
        let show = show_of(card)?;
        let row = self.rows.iter().find(|r| r.identity == HomeHubIdentity::ContinueWatching)?;
        row.elems.iter().copied().find(|elem| self.cw_cards.get(elem)
            .is_some_and(|held| held.sid == card.sid && show_of(held) == Some(show)))
    }

    /// The return half of [`Self::rebind_shows`]. A page that was left and comes back is mounted
    /// on the CURRENT catalog before its memory arrives, so a show whose next episode replaced the
    /// one it remembers (the hold on the return from the player lets that land first) holds a
    /// fresh element for the new card while the memory names the old. Hand the remembered element
    /// to the new card, so the tile, and the focus on it, are the same; a fresh key that held that
    /// element takes the displaced one's number (both are fresh). The rows were projected from the
    /// numbers before the swap, so a swap invalidates the projection
    /// ([`Self::invalidate_projection`]) and the next sync projects every row again from the keys. Same rules as `rebind_shows`: the same server and show, a card the
    /// row no longer holds, and not a window that slid.
    fn adopt_shows(&mut self, memory: &HomeMemory, view: HubsView<'_>) {
        if memory.cw_shows.is_empty() { return }
        let Some(hub) = self.rows.iter().position(|r| r.identity == HomeHubIdentity::ContinueWatching)
            .and_then(|row| self.hub(view, row)) else { return };
        if hub.offset != memory.cw_offset { return }
        let items = &hub.items[..hub.items.len().min(MAX_ITEMS)];
        let held: HashSet<(plx_plex::plex::ServerId, &str)> =
            items.iter().filter(|item| !item.rk.is_empty()).map(|item| (item.sid, item.rk.as_str())).collect();
        let mut gone: Vec<&(u32, plx_plex::plex::ServerId, String, String)> = memory.cw_shows.iter()
            .filter(|(_, sid, rk, _)| !held.contains(&(*sid, rk.as_str()))).collect();
        let keys = Arc::make_mut(&mut self.items);
        let mut changed = false;
        for item in items {
            let Some(show) = show_of(item) else { continue };
            if item.rk.is_empty() { continue }
            let named = |key: &HomeItemKey| matches!(&key.identity,
                HomeItemIdentity::Item { hub, sid, rk } if *hub == HomeHubIdentity::ContinueWatching && *sid == item.sid && **rk == *item.rk);
            if memory.items.iter().any(named) { continue }
            let Some(at) = gone.iter().position(|(_, sid, _, s)| *sid == item.sid && s == show) else { continue };
            let (elem, ..) = *gone.remove(at);
            let (Some(mine), other) = (keys.iter().position(named), keys.iter().position(|k| k.elem == elem)) else { continue };
            let displaced = keys[mine].elem;
            if let Some(other) = other { keys[other].elem = displaced; }
            keys[mine].elem = elem;
            self.rebound.insert(elem);
            changed = true;
        }
        // The elements were swapped between keys, not their identities or places: the indexes
        // stand, and the rows, which list the elements the keys held a moment ago, do not.
        if changed { self.invalidate_projection(); }
    }

    /// Keep the Continue Watching cards the projection just removed (by element, so a later
    /// publication cannot make a ghost show another card) and remember the row's cards for the next.
    fn stash_removed_continue_watching(&mut self, view: HubsView<'_>) {
        let now: HashMap<u32, Arc<PmsMovie>> = self.rows.iter().position(|r| r.identity == HomeHubIdentity::ContinueWatching)
            .and_then(|row| Some((self.hub(view, row)?, &self.rows[row])))
            .map(|(hub, row)| row.elems.iter().copied().zip(hub.items.iter().cloned()).collect())
            .unwrap_or_default();
        for (elem, movie) in std::mem::take(&mut self.cw_cards) {
            if !now.contains_key(&elem) {
                self.ghost_cards.insert(ui_cards::elem_key(&elem), (elem, movie));
            }
        }
        self.cw_cards = now;
        self.cw_offset = self.rows.iter().position(|r| r.identity == HomeHubIdentity::ContinueWatching)
            .and_then(|row| self.hub(view, row)).map_or(0, |hub| hub.offset);
    }

    /// Bound the key tables. A key is only needed while its card is shown, was just shown (so a
    /// focus on a card that rotated out can recover to its row), or is the focus. Volatile keys
    /// (a `Slot` item, an item of an `Ephemeral` hub) carry their generation and can never match
    /// again once their publication is gone, so those go in the next sweep, which runs once
    /// [`KEY_PRUNE_BATCH`] keys have left the page (closing the gaps moves every key behind them,
    /// so a sync that changed a row or two does not pay for it) or the table is over its bound;
    /// stable keys stay until the table outgrows twice the shown cards plus 256, then the oldest
    /// go (elems are minted in order).
    /// An `Ephemeral` group of an older generation is never projected again. A remembered cursor
    /// older than what is retained recovers to the first row (`reconcile`). A Home whose hubs are
    /// stable and whose cards carry rating keys, under the cap, drops nothing.
    ///
    /// Each row's remembered card (`remembered`, the engine's cursor per group) is kept whether or
    /// not the row holds cards now: a row the ring released is a row of placeholders, and the card
    /// the user left in it must still be the card they return to. One key per row.
    fn prune_keys(&mut self, removed: &HashSet<u32>, generation: u32, focus: Option<u32>,
        remembered: &[(GroupId, u32)]) {
        let now = &self.elem_at;
        self.since_prune += removed.len();
        let stale: Vec<usize> = self.groups.iter().enumerate()
            .filter(|(_, key)| matches!(key.identity, HomeHubIdentity::Ephemeral { generation: g, .. } if g != generation))
            .map(|(at, _)| at).collect();
        // The sweep of the item keys is batched (`KEY_PRUNE_BATCH`): a sync that changed a row or
        // two only leaves a handful of keys behind, and closing their gaps moves every key after
        // them, in the table and in the position indexes. It runs when enough have left the page,
        // or at once when the table stands over its bound.
        let swept = self.since_prune >= KEY_PRUNE_BATCH || self.items.len() > key_cap(now.len());
        let mut drop: Vec<usize> = Vec::new();
        if swept {
            #[cfg(test)]
            { self.cost.sweeps += 1; }
            self.since_prune = 0;
            let pinned: HashSet<u32> = remembered.iter().map(|&(_, elem)| elem).collect();
            // shown now, or a sync ago (`removed` is what left the page this sync), or the focus
            let shown = |elem: u32| now.contains_key(&elem) || removed.contains(&elem) || Some(elem) == focus;
            let live = |elem: u32| shown(elem) || pinned.contains(&elem);
            drop = self.items.iter().enumerate()
                .filter(|(_, key)| {
                    let volatile = match &key.identity {
                        HomeItemIdentity::Slot { .. } => true,
                        HomeItemIdentity::Item { hub, .. } => matches!(hub, HomeHubIdentity::Ephemeral { .. }),
                    };
                    // a placeholder's key is a pure function of its publication: never worth keeping
                    volatile && !shown(key.elem)
                })
                .map(|(at, _)| at)
                .collect();
            let cap = key_cap(now.len());
            let kept = self.items.len() - drop.len();
            if kept > cap {
                let dropped: HashSet<u32> = drop.iter().map(|&at| self.items[at].elem).collect();
                let held = unlive_excess(
                    self.items.iter().map(|key| key.elem),
                    |elem| live(elem) || dropped.contains(&elem),
                    kept - cap,
                    EvictOrder::Elem,
                );
                drop.extend(self.items.iter().enumerate().filter(|(_, key)| held.contains(&key.elem)).map(|(at, _)| at));
            }
        }
        // The tables compact in place and the indexes follow the positions they moved: no identity
        // is cloned or hashed again for the entries that stay.
        // (a table shared with the memory is detached only when something goes)
        let moved = if drop.is_empty() { None } else { Compaction::remove(Arc::make_mut(&mut self.items), drop) };
        if let Some(moved) = moved {
            self.item_index.retain(|_, keys| {
                keys.by_rk.retain(|_, held| {
                    held.retain_mut(|(_, at)| moved.follow_in_place(at));
                    !held.is_empty()
                });
                keys.slots.retain(|_, at| moved.follow_in_place(at));
                !keys.is_empty()
            });
        }
        if let Some(moved) = Compaction::remove(&mut self.groups, stale) {
            self.group_index.retain(|_, at| moved.follow_in_place(at));
        }
    }

    fn identity_of(item: &PmsMovie) -> Option<(plx_plex::plex::ServerId, String)> {
        (!item.rk.is_empty()).then(|| (item.sid, item.rk.clone()))
    }

    fn same_item(item: &PmsMovie, identity: &(plx_plex::plex::ServerId, String)) -> bool {
        item.sid == identity.0 && item.rk == identity.1
    }

    fn hero_by_identity<'a>(
        view: HubsView<'a>,
        identity: &(plx_plex::plex::ServerId, String),
    ) -> Option<HeroRef<'a>> {
        (0..view.hero_count())
            .filter_map(|i| view.hero(i))
            .find(|h| Self::same_item(h.item, identity))
    }

    fn first_hero(view: HubsView<'_>) -> Option<HeroRef<'_>> {
        view.hero(0).or_else(|| {
            let hub = view.hub(0)?;
            Some(HeroRef {
                item: hub.items.first()?,
                source: hub.source,
            })
        })
    }

    /// Keep the carousel on a hero the pool holds. When its hero has LEFT the pool (a finished
    /// film off Continue Watching, a watched episode replaced by the next under another key — the
    /// post-playback refetch), the billboard goes where the Continue Watching focus goes, by the
    /// same owner rule (`next_episode_of`): the show's next episode, else the hero now at the SAME
    /// index — the one after it, whose art the billboard already holds as its next neighbour
    /// (`prefetch_order`). Restarting at hero 0 put another title, one the billboard
    /// had no reason to hold, under the viewer the moment they came back (owner report 2026-10-16,
    /// "an unpleasant home hero reload"). With no hero before it, the rotation starts at the first.
    fn reconcile_carousel(&mut self, view: HubsView<'_>) {
        let n = view.hero_count();
        let at = |id: &(plx_plex::plex::ServerId, String)| {
            (0..n).find(|&i| view.hero(i).is_some_and(|h| Self::same_item(h.item, id)))
        };
        if let Some(index) = self.carousel.as_ref().and_then(at) {
            self.anchor_carousel(view, index);
            return;
        }
        let successor = self.carousel.as_ref().and(self.carousel_anchor.as_ref()).filter(|_| n > 0).map(|anchor| {
            anchor
                .show
                .as_ref()
                .and_then(|(sid, show)| {
                    (0..n).find(|&i| view.hero(i).is_some_and(|h| h.item.sid == *sid && show_of(h.item) == Some(show)))
                })
                .unwrap_or(anchor.index.min(n - 1))
        });
        self.outgoing = None;
        self.hero_slide.jump(1.0);
        let index = successor.or((n > 0).then_some(0));
        self.carousel = index
            .and_then(|i| view.hero(i))
            .or_else(|| Self::first_hero(view))
            .and_then(|h| Self::identity_of(h.item));
        match index.filter(|_| self.carousel.is_some()) {
            Some(i) => self.anchor_carousel(view, i),
            None => self.carousel_anchor = None,
        }
    }

    fn anchor_carousel(&mut self, view: HubsView<'_>, index: usize) {
        // Runs on every tick: compare borrowed before allocating.
        let show = view.hero(index).and_then(|h| Some((h.item.sid, show_of(h.item)?)));
        if self.carousel_anchor.as_ref().is_some_and(|a| {
            a.index == index && a.show.as_ref().map(|(sid, show)| (*sid, show.as_str())) == show
        }) {
            return;
        }
        let show = show.map(|(sid, show)| (sid, show.to_owned()));
        self.carousel_anchor = Some(CarouselAnchor { index, show });
    }

    fn selected_hero<'a>(&self, view: HubsView<'a>) -> Option<HeroRef<'a>> {
        self.carousel
            .as_ref()
            .and_then(|id| Self::hero_by_identity(view, id))
            .or_else(|| Self::first_hero(view))
    }

    /// **The focus preview's item**: the shelf card focus rests on, when it is a library title
    /// the hero area can describe (a movie, show, season, episode or collection with a rating
    /// key). A Live TV channel, a placeholder slot and a linked heading preview nothing, and
    /// neither does the hero itself: the carousel is already showing that title.
    fn preview_focus<'a>(&self, view: HubsView<'a>, focus: Option<Located>) -> Option<&'a PmsMovie> {
        // The "Xem thêm" tile previews the row's last card: the header and backdrop the
        // viewer was reading stay standing instead of folding back to the carousel.
        let (row, col) = match focus {
            Some(Located::Item(row, col)) => (row, col),
            Some(Located::SeeMore(row)) => (row, self.rows.get(row)?.elems.len().checked_sub(1)?),
            _ => return None,
        };
        self.item_at(view, row, col)
            .filter(|m| !m.rk.is_empty() && (0..=plx_data::pms::KIND_COLLECTION).contains(&m.kind))
    }

    /// The card named by `id` in the rows the page currently holds, if it is still there.
    fn item_by_identity<'a>(&self, view: HubsView<'a>, id: &(plx_plex::plex::ServerId, String)) -> Option<&'a PmsMovie> {
        (0..self.rows.len()).filter_map(|row| self.hub(view, row))
            .flat_map(|hub| hub.items.iter())
            .map(|m| &**m)
            .find(|m| m.sid == id.0 && m.rk == id.1)
    }

    /// Can the header's Play button play `item` straight away? A movie or
    /// episode resumes in place; a show/season resolves its next episode
    /// through the same landing the old hero Play used (`activate_card`).
    /// A collection, a channel and a placeholder have no Play.
    fn playable(item: &PmsMovie) -> bool {
        !item.rk.is_empty() && (0..=plx_data::pms::KIND_EPISODE).contains(&item.kind)
    }

    /// The title the header stands on when no shelf card holds focus: the
    /// last card focus rested on, else the dwelled backdrop's, else the
    /// first row's first title (Home opens on Continue Watching, so the
    /// header and its Play stand from the first frame).
    fn standing_item<'a>(&self, view: HubsView<'a>) -> Option<&'a PmsMovie> {
        self.header_item.as_ref().and_then(|id| self.item_by_identity(view, id))
            .or_else(|| self.preview_art.as_ref().and_then(|id| self.item_by_identity(view, id)))
            .or_else(|| self.hub(view, 0).and_then(|hub| hub.items.iter()
                .map(|m| &**m).find(|m| !m.rk.is_empty()
                    && (0..=plx_data::pms::KIND_COLLECTION).contains(&m.kind))))
    }

    /// The title the header names for `focus`: the focused card at once,
    /// else the standing one (Play and the strip keep the header whole).
    fn header_item_for<'a>(&self, view: HubsView<'a>, focus: Option<Located>) -> Option<&'a PmsMovie> {
        self.preview_focus(view, focus).or_else(|| self.standing_item(view))
    }

    /// The title the Play button acts on, if it stands at all.
    fn play_item<'a>(&self, view: HubsView<'a>) -> Option<&'a PmsMovie> {
        // Play stands only for Continue Watching: once focus rests on a
        // card below it, no Play; before any card, the first row stands
        // only when it IS the deck.
        let in_deck = if self.header_item.is_some() {
            self.header_in_deck
        } else {
            self.rows.first().is_some_and(|r| r.identity == HomeHubIdentity::ContinueWatching)
        };
        if !in_deck { return None; }
        self.standing_item(view).filter(|item| Self::playable(item))
    }

    /// The row Down from Play returns to.
    fn play_return_row(&self) -> Option<usize> {
        match self.play_return.and_then(|elem| self.locate(elem)) {
            Some(Located::Item(row, _)) => Some(row),
            _ => (!self.rows.is_empty()).then_some(0),
        }
    }

    /// **What the backdrop shows**: the preview card's art once it has dwelled
    /// ([`Self::preview_art`]). It stands while focus is on a shelf and after focus
    /// leaves for the strip — there is no carousel to fall back to (owner,
    /// 2026-12-15: the hero carousel is gone; the header and backdrop follow the
    /// focused poster, and the first row is Continue Watching). Before the first
    /// dwell the pool's first title stands in, so Home never opens on a bare wash.
    /// The identity beside it is the bind's change key; there is no outgoing slide
    /// layer (the bind's held-art dissolve covers the switch).
    fn backdrop_display<'a>(&self, view: HubsView<'a>, _focus: Option<Located>)
        -> (Option<&'a PmsMovie>, Option<(plx_plex::plex::ServerId, String)>, Option<&'a PmsMovie>) {
        if let Some(item) = self.preview_art.as_ref().and_then(|id| self.item_by_identity(view, id)) {
            return (Some(item), self.preview_art.clone(), None);
        }
        // Before the first dwell the header's standing title is the backdrop
        // too, so art, copy and Play never name different films.
        match self.standing_item(view) {
            Some(item) => (Some(item), Some((item.sid, item.rk.clone())), None),
            None => (self.selected_hero(view).map(|h| h.item), self.carousel.clone(), None),
        }
    }

    #[cfg(test)]
    fn outgoing_hero<'a>(&self, view: HubsView<'a>) -> Option<HeroRef<'a>> {
        self.outgoing
            .as_ref()
            .and_then(|id| Self::hero_by_identity(view, id))
    }

    fn carousel_index(&self, view: HubsView<'_>) -> usize {
        Self::index_of(view, self.carousel.as_ref())
    }

    /// Where the hero named `id` stands in the pool (0 for none).
    fn index_of(view: HubsView<'_>, id: Option<&(plx_plex::plex::ServerId, String)>) -> usize {
        id.and_then(|id| (0..view.hero_count()).find(|&i| view.hero(i).is_some_and(|h| Self::same_item(h.item, id))))
            .unwrap_or(0)
    }

    /// **Is a press standing on one of this page's hero controls?** Read from the press machine
    /// through the context, never mirrored: [`PressRead::live`] (a press that can still commit, and
    /// through its commit: it ends with the spring-back, not at the commit) and its `owner` (the
    /// element the press was armed on, retained after the arm is gone), and the owner is a hero
    /// control when [`Self::locate`] says so.
    ///
    /// **Why the billboard holds for it.** A hero control's press (Play, Info, the bookmark disc)
    /// commits about 200 ms after OK goes down (the release is held for `MIN_DIP_MS`, 90 ms, and the
    /// commit follows it by `COMMIT_MS`, 120 ms), and its `activate` re-reads the title the
    /// billboard shows AT THE COMMIT ([`Self::selected_hero`]), because the press armed on an
    /// element, not on a title. Pressing the control that already holds focus moves no focus, so
    /// nothing restarted the 8 s countdown: if it ran out inside the dip, the carousel turned and the
    /// press that was accepted against one title (a person's OK a moment before the flip; a scripted
    /// `press home.hero.play --rk X`) played the next page's. While this is true the countdown
    /// restarts from its full length every tick ([`Self::restart_hero_countdown`], the reset a focus
    /// move already makes), so no turn falls due inside the press and none is OWED once it has
    /// settled: the next one comes a full interval later, not on the first tick after Play or Info
    /// when the person is coming back to Home. [`Self::flip`] refuses as well, for the writers the
    /// countdown does not drive.
    fn hero_press_armed(&self, press: &PressRead<u32>) -> bool {
        press.live && matches!(self.focused_loc(press.owner), Some(Located::Hero(_)))
    }

    /// Start the 8 s countdown again from its full length: the ONE reset. A turn (`flip`), an
    /// uncover, a focus move by a person or a script, a page that is off the hero or has a shelf
    /// holding focus, and a press standing on a hero control ([`Self::hero_press_armed`]) all end
    /// here, so "what restarts the carousel's clock" has one spelling.
    fn restart_hero_countdown(&mut self) {
        self.hero_auto = HERO_AUTO_S;
    }

    /// Turn the billboard one page (`dir` is +1 or -1). **Every writer of the shown title that a person
    /// or the countdown drives goes through here** (the 8 s auto-advance, `HomeCmd::Flip`, Left/Right at
    /// the hero's edge), so the one refusal below, [`Self::hero_press_armed`], holds for all three. A
    /// refused turn changes nothing and is not owed: the countdown has no turn pending for it (it
    /// restarts while the press stands, in `tick`), and `HomeCmd::Flip` and an edge key are a request
    /// the caller makes again once the press has settled. The two writers it does not cover are not a
    /// person's: `HomeCmd::SelectHero` / `PinHero` (the dev scenarios' direct selection) and
    /// [`Self::reconcile_carousel`] (the title LEFT the pool, which no press can hold).
    fn flip(&mut self, view: HubsView<'_>, dir: i32, press: &PressRead<u32>) -> bool {
        // The carousel is gone (owner, 2026-12-15): no auto-advance, no edge-key
        // turn, no dev flip. The pool state remains only as the backdrop's
        // pre-dwell stand-in and for page memory.
        let _ = (view, dir, press);
        return false;
        #[allow(unreachable_code)]
        let n = view.hero_count();
        if n <= 1 || self.hero_flip_cd > 0.0 || self.hero_press_armed(press) {
            return false;
        }
        let cur = self.carousel_index(view).min(n - 1);
        let next = (cur as i32 + dir).rem_euclid(n as i32) as usize;
        let Some(current) = view.hero(cur).and_then(|h| Self::identity_of(h.item)) else {
            return false;
        };
        let Some(incoming) = view.hero(next).and_then(|h| Self::identity_of(h.item)) else {
            return false;
        };
        self.tint.leave();
        self.outgoing = Some(current);
        self.carousel = Some(incoming);
        self.hero_dir = dir as f32;
        self.hero_slide.jump(0.0);
        self.hero_flip_cd = HERO_FLIP_CD;
        self.restart_hero_countdown();
        // One line per page TURN (a key press or the 8 s advance, never a frame): the demo film
        // reads the pages it showed from these (`tools/site_video.py`, `hero_pool.logged`, `hero_pool.turns`).
        if let Some(page) = view.hero(next) {
            plx_base::eventlog::log(&format!("home: hero page slot {next} rk={}", page.item.rk));
        }
        true
    }

    /// **Left/Right on the Play button walks Continue Watching** (owner,
    /// 2026-12-15): the header, backdrop and Play retitle to the previous /
    /// next film in the deck, focus staying on Play; Down then seats on
    /// that film's poster. Ends clamp — no wrap.
    fn step_deck(&mut self, view: HubsView<'_>, dir: i32) -> bool {
        let Some(row) = self.rows.iter()
            .position(|r| r.identity == HomeHubIdentity::ContinueWatching) else {
            return false;
        };
        let Some(hub) = self.hub(view, row) else { return false };
        if hub.items.is_empty() { return false; }
        let current = self.header_item.as_ref()
            .and_then(|id| hub.items.iter().position(|m| m.sid == id.0 && m.rk == id.1))
            .unwrap_or(0);
        let next = (current as i32 + dir).clamp(0, hub.items.len() as i32 - 1) as usize;
        if next == current && self.header_item.is_some() { return false; }
        let item = &hub.items[next];
        self.header_item = Some((item.sid, item.rk.clone()));
        self.header_in_deck = true;
        self.preview_art = Some((item.sid, item.rk.clone()));
        self.play_return = self.rows[row].elem_at_col(next);
        // The poster selection below moves with the film (owner,
        // 2026-12-15): the shelf is told the held card moved deliberately,
        // so its pop/scroll follow instead of staying on the old poster.
        if let Some(shelf) = self.grid.shelves.get_mut(row) {
            shelf.held_moved(next);
        }
        true
    }

    /// **The poster the picture treats as selected**: the focused card, or
    /// — while focus stands on Play — the Continue Watching poster Play
    /// names, so Left/Right on Play moves the selection below with the
    /// film (owner, 2026-12-15). The engine's focus itself stays on Play;
    /// Down seats on this poster ([`Self::seat`]).
    fn selection_grid(&self, focus: Option<FocusKey<u32>>) -> Option<(usize, usize)> {
        if let Some(at) = self.focused_grid(focus) {
            return Some(at);
        }
        if !matches!(self.focused_loc(focus), Some(Located::Hero(_))) {
            return None;
        }
        match self.play_return.and_then(|elem| self.locate(elem)) {
            Some(Located::Item(row, col))
                if self.rows.get(row).is_some_and(|r| r.identity == HomeHubIdentity::ContinueWatching) =>
            {
                Some((row, col))
            }
            _ => None,
        }
    }

    fn slide_offsets(&self) -> Option<(f32, f32)> {
        self.outgoing.as_ref()?;
        Some((
            -self.hero_dir * self.hero_slide.pos * SCR_W,
            self.hero_dir * (1.0 - self.hero_slide.pos) * SCR_W,
        ))
    }

    fn locate(&self, elem: u32) -> Option<Located> {
        match elem {
            HERO_PLAY_ELEM => return Some(Located::Hero(0)),
            HERO_INFO_ELEM => return Some(Located::Hero(1)),
            HERO_WATCHLIST_ELEM => return Some(Located::Hero(2)),
            _ => {}
        }
        if elem & HEADING_BASE != 0 {
            return self.rows.iter().position(|row| {
                heading_elem(row.group) == elem && row.link.is_some()
            }).map(Located::Heading);
        }
        if elem & SEEMORE_BASE != 0 {
            return self.rows.iter().position(|row| {
                see_more_elem(row.group) == elem && row.see_more.is_some()
            }).map(Located::SeeMore);
        }
        self.elem_at
            .get(&elem)
            .map(|&(row, col)| Located::Item(row as usize, col as usize))
    }

    fn focused_loc(&self, focus: Option<FocusKey<u32>>) -> Option<Located> {
        focus
            .filter(|k| k.entry == self.entry)
            .and_then(|k| self.locate(k.elem))
    }

    fn focused_grid(&self, focus: Option<FocusKey<u32>>) -> Option<(usize, usize)> {
        match self.focused_loc(focus)? {
            Located::Item(row, col) => Some((row, col)),
            // The tile stands in the shelf at the column after its last card, so the shelf
            // scroll, band and dim read it as the card it is drawn as.
            Located::SeeMore(row) => Some((row, self.rows.get(row)?.elems.len())),
            Located::Hero(_) | Located::Heading(_) => None,
        }
    }

    /// The row a focused linked heading heads.
    fn focused_heading(&self, focus: Option<FocusKey<u32>>) -> Option<usize> {
        match self.focused_loc(focus)? {
            Located::Heading(row) => Some(row),
            Located::Hero(_) | Located::Item(..) | Located::SeeMore(_) => None,
        }
    }

    /// The row the picture treats as focused: a card's, a heading's, or
    /// Play's return row (Play stands over it; every other row still hides).
    fn focused_row(&self, focus: Option<FocusKey<u32>>) -> Option<usize> {
        match self.focused_loc(focus)? {
            Located::Item(row, _) | Located::Heading(row) | Located::SeeMore(row) => Some(row),
            Located::Hero(_) => self.play_return_row(),
        }
    }

    /// **The shelf the page rests on for the ENGINE's `focus`**: the focused card's or linked
    /// heading's, and the first for the billboard (`ui_cards::grid_rest_scroll` rests row 0 at the
    /// head), so a fold to the billboard brings the page back to the first shelf instead of leaving
    /// the deep rest it had under the hidden shelves. `None` (the top bar, nothing focused) leaves
    /// the rest where it was.
    ///
    /// The picture's focus is not this: the billboard stays "focused" in the picture until the dive
    /// is half way (`activation_elem`), so resting by it kept the page's last deep target through
    /// the fold and the first Down drew the deep shelves on its way back up.
    fn rest_row(&self, focus: Option<FocusKey<u32>>) -> Option<usize> {
        match self.focused_loc(focus)? {
            Located::Item(row, _) | Located::Heading(row) | Located::SeeMore(row) => Some(row),
            // Play stands over the row it returns to: that row keeps its rest.
            Located::Hero(_) => self.play_return_row(),
        }
    }

    /// The row style row `row`'s shelf is drawn in ([`style_of`]).
    fn row_style(&self, row: usize) -> &'static RowStyle {
        self.rows.get(row).map_or(&RowStyle::HOME, |r| style_of(&r.identity))
    }

    /// **Is `row` the Continue Watching row standing at the head of the page?** Its stills are in
    /// view on BOTH pages: at the hero's resting place (the row stands at [`PEEK_Y`], whole, under
    /// the billboard) and at the grid's (the top row, under the top bar). Focus coming onto it
    /// therefore never moves the page ([`Self::on_grid_page`]).
    fn holds_page(&self, row: usize) -> bool {
        row == 0 && self.rows.first().is_some_and(|r| r.identity == HomeHubIdentity::ContinueWatching)
    }

    /// **Is `loc` on the grid's page** (the page the shelves rest on) rather than the hero's? A
    /// shelf is; the hero is not; the Continue Watching row ([`Self::holds_page`]) is on whichever
    /// page the screen is resting at (`snap_target`), so a key's move between it and the hero, or
    /// between it and the shelf under it from the grid, crosses no door and leaves the page where it is.
    fn on_grid_page(&self, loc: Located) -> bool {
        match loc {
            // Play stands on the grid page with its row; only the status
            // read-out's action (no rows) is off it. Calling Play off-grid
            // armed the press remap, and OK on Play landed on the poster
            // focus had left.
            Located::Hero(_) => !self.rows.is_empty(),
            Located::Item(row, _) | Located::Heading(row) | Located::SeeMore(row) => !self.holds_page(row) || self.snap_target >= 0.5,
        }
    }

    /// The shelf column's geometry over this page's rows ([`ShelfColumn`]).
    fn column(&self) -> ShelfColumn<impl Fn(usize) -> HomeRowKind + '_> {
        ShelfColumn {
            rows: self.rows.len(),
            policy: self.caption_policy,
            kind_of: move |i| self.rows.get(i).map_or(HomeRowKind::Poster, |r| row_kind(&r.identity)),
        }
    }

    /// **The SETTLED top of shelf `row`** ([`ShelfColumn::top`]). A scroll target and a settled rect
    /// are computed from this, never from the live band.
    fn shelf_top(&self, row: usize, band_row: Option<usize>, open: f32) -> f32 {
        self.column().top(row, band_row, open)
    }

    /// The scroll a focused shelf RESTS at ([`ShelfColumn::rest`]).
    fn rest_scroll_of(&self, row: usize) -> f32 {
        self.column().rest(row)
    }

    /// The document's end ([`ShelfColumn::max_scroll`]).
    fn max_scroll(&self) -> f32 {
        self.column().max_scroll()
    }

    /// The row whose label band is open (or opening) for `focus` — the focused card's row, `None`
    /// on a linked heading, and `fallback` (the row a hero→grid door would open) otherwise.
    /// The band the shelf at `row` opens when focused (`None`, a linked heading focused, opens none):
    /// the Continue Watching deck's is its own ([`shelf_policy`]).
    fn band_open_at(&self, row: Option<usize>) -> f32 {
        row.and_then(|row| self.rows.get(row)).map_or_else(|| band_open_of(false, self.caption_policy),
            |hub| ui_cards::band_open_for(plx_ui::caption_policy::band_h(&hub_policy(&hub.identity, self.caption_policy))))
    }

    fn band_row(&self, focus: Option<FocusKey<u32>>, fallback: usize) -> Option<usize> {
        match self.focused_loc(focus) {
            Some(Located::Item(row, _)) | Some(Located::SeeMore(row)) => Some(row),
            Some(Located::Heading(_)) => None,
            Some(Located::Hero(_)) => self.play_return_row().or(Some(fallback)),
            None => Some(fallback),
        }
    }

    /// Where a row's linked heading leads, if it has one.
    fn linked(&self, row: usize) -> Option<&plx_plex::plex::collections::CollectionRef> {
        self.rows.get(row)?.link.as_ref()
    }

    /// The linked heading of `row`: title case, the hub's own title, its collection's member count
    /// and its source annotation.
    fn heading_widget<'a>(&self, view: HubsView<'a>, row: usize) -> Option<LinkedHeading<'a>> {
        self.linked(row)?;
        let hub = self.hub(view, row)?;
        Some(LinkedHeading::heading(hub.title, hub.source).total(hub.total))
    }

    /// The heading's face: its cap top rides the row exactly as an unlinked heading does.
    fn heading_rect(&self, view: HubsView<'_>, row: usize, measure: &dyn Measure, at: At,
        focus: Option<FocusKey<u32>>) -> Option<Rect> {
        let heading = self.heading_widget(view, row)?;
        let m = heading.measure(measure);
        let focused = self.focused_heading(focus) == Some(row);
        let y = match at {
            At::Drawn => heading_y(self.grid.base_y(row), self.grid.lift(row)),
            At::SpringTarget => GRID_TOP_Y + self.shelf_top(row, self.band_row(focus, row), self.band_open_at(self.band_row(focus, row)))
                - self.grid.scroll_target - TITLE_DY - self.row_style(row).heading_rise,
        };
        Some(heading.face_rect(MARGIN_X, y, f32::from(focused), &m))
    }

    fn visible_focus(&self, focus: Option<FocusKey<u32>>) -> Option<FocusKey<u32>> {
        focus.map(|key| FocusKey {
            entry: key.entry,
            elem: self.activation_elem(key.elem),
        })
    }

    fn hub<'a>(&self, view: HubsView<'a>, row: usize) -> Option<HubRef<'a>> {
        (row < self.rows.len()).then(|| view.hub(row)).flatten()
    }

    fn item_at<'a>(&self, view: HubsView<'a>, row: usize, col: usize) -> Option<&'a PmsMovie> {
        self.hub(view, row)?.items.get(col).map(|m| &**m)
    }

    /// Has the snap dive landed: the one input of the backdrop's picture that the backdrop does not
    /// own (`Backdrop::draw`). Exactly 0 only once the spring has parked on its target:
    /// `update` lands the dive (`Spring::land`) once it is within a hair of it, which a bare `step`
    /// never does.
    fn dive_rests(&self) -> bool {
        self.snap.vel == 0.0
    }

    fn env(&self, dt: f32) -> Env {
        let mut env = Env::inert();
        env.dt = dt;
        env.sp = self.snap.pos;
        env.hero_a = hero_alpha(self.snap.pos, 0.55);
        env
    }

    fn layout_grid(&mut self) {
        let rows = std::mem::take(&mut self.rows);
        self.layout_grid_of(&rows);
        self.rows = rows;
    }

    /// [`Self::layout_grid`] for `rows`, the projection the shelves stand for (a publication lays
    /// them out before it adopts them as `self.rows`).
    fn layout_grid_of(&mut self, rows: &[HubProjection]) {
        for (shelf, hub) in self.grid.shelves.iter_mut().zip(rows) {
            shelf.set_caption_policy(Some(hub_policy(&hub.identity, self.caption_policy)));
        }
        let top = PEEK_Y + (GRID_TOP_Y - PEEK_Y) * self.snap.pos;
        let mut flow = 0.0;
        for (shelf, hub) in self.grid.shelves.iter_mut().zip(rows) {
            shelf.set_base_y(top + flow - self.grid.scroll_y.pos * self.snap.pos);
            flow += style_of(&hub.identity).pitch_fixed() + shelf.under_band();
        }
    }

    /// `cx` is the PICTURE's view of focus (the shelves read it, and read none until the dive has
    /// reached them); `engine` is the engine's own focus, which the page rests by ([`Self::rest_row`]).
    fn update_grid<H: HomeLike>(&mut self, view: HubsView<'_>, cx: &Cx<'_, H>, engine: Option<FocusKey<u32>>,
        fx: &mut Effects<'_, H>, t: Tick) {
        let dt = t.dt();
        // While Play holds focus the deck's named poster is the selection:
        // its shelf ticks held on that card so the pop/scroll follow
        // Left/Right on Play.
        let focused = self.selection_grid(cx.focus.current);
        let held = focused.filter(|_| self.focused_grid(cx.focus.current).is_none());
        // Until the dive has reached the shelves the engine's card is not the picture's focus: the
        // shelves read none (they let go) and keep what the moves said, so the card grows from
        // rest when they wake rather than being adopted whole.
        let dormant = self.snap.pos <= 0.5;
        let mut shelves = std::mem::take(&mut self.grid.shelves);
        let mut on_screen: Option<(usize, usize)> = focused
            .and_then(|(row, _)| view.catalog_hub_index(row))
            .map(|row| (row.index(), row.index()));
        let mut fallback_view_row: Option<usize> = focused.map(|(row, _)| row);
        for (row, shelf) in shelves.iter_mut().enumerate() {
            // the Continue Watching row stands in view on the hero's page: it is live there
            let asleep = dormant && !self.holds_page(row);
            shelf.dormant(asleep);
            let top = heading_y(shelf.base_y(), shelf.heading_lift());
            let bottom = shelf.base_y() + self.row_style(row).h + shelf.under_band();
            let visible = !asleep && on_axis(top, bottom - top, SCR_H, 0.0);
            if visible {
                fallback_view_row.get_or_insert(row);
                if let Some(catalog_row) = view.catalog_hub_index(row).map(|r| r.index()) {
                    on_screen = Some(on_screen.map_or((catalog_row, catalog_row), |(lo, hi)| {
                        (lo.min(catalog_row), hi.max(catalog_row))
                    }));
                }
            }
            let mut src = self.cards_with(cx, view, row);
            // A row with a "Xem thêm" tile does not page: the row is the preview and the
            // tile its door, standing after the loaded window where focus can reach it
            // instead of receding through the whole listing.
            src.paging = visible && self.rows[row].see_more.is_none() && focused.is_some_and(|(r, col)|
                r == row && col.saturating_add(ui_cards::PAGE_EDGE_CARDS) >= self.rows[row].elems.len());
            // The shelf skips a row at exact rest with nothing focused, and parks one that has
            // settled once focus left it.
            let want = match held.filter(|(r, _)| *r == row) {
                Some((_, col)) => shelf.on_held(&ScreenEvent::Tick(t), cx, &src, fx, col),
                None => shelf.on(&ScreenEvent::Tick(t), cx, &src, fx),
            };
            let offset = self.hub(view, row).map_or(0, |hub| hub.offset);
            let wanted = matches!(want, Some(ui_cards::CardEvent::Want(_)));
            if shelf.page_cancel(cx, &src, offset, visible).is_some() {
                if let Some(cmd) = self.hub(view, row).and_then(|hub| hub_page_cmd(&hub,
                    |sid, id, key| HubsCmd::CancelPage { sid, id, key })) {
                    fx.push(Fx::App(AppFx::Store(StoreId::Hubs, StoreCmd::Hubs(cmd))));
                }
            }
            if let Some(edge) = shelf.page_ask(cx, &src, wanted, offset, visible) {
                let before = edge == ui_cards::PageEdge::Before;
                if let Some(cmd) = self.hub(view, row).and_then(|hub| hub_page_cmd(&hub,
                    |sid, id, key| HubsCmd::Page { sid, id, key, before, seen: view.catalog_generation() })) {
                    fx.push(Fx::App(AppFx::Store(StoreId::Hubs, StoreCmd::Hubs(cmd))));
                }
            }
        }
        self.grid.shelves = shelves;
        if !self.ghost_cards.is_empty() && !self.grid.shelves.iter().any(Shelf::landing_pending) {
            self.ghost_cards.clear();
        }
        // The store holds cards for the rows in view and `HOLD_MARGIN` either side (`HoldBand` asks
        // for `HOLD_SLACK` more, once, so a scroll does not re-send the band on every row); the rest
        // keep a descriptor.
        let catalog_len = view.catalog_hub_count();
        if catalog_len > 0 {
            let band = on_screen.unwrap_or_else(|| {
                let row = fallback_view_row
                    .and_then(|row| view.nearest_catalog_row(row))
                    .map_or(0, |r| r.index());
                (row, row)
            });
            if let Some((lo, hi)) = self
                .hold
                .next(band, catalog_len)
                .and_then(|hold| view.catalog_hold_band(hold))
            {
                fx.push(Fx::App(AppFx::Store(StoreId::Hubs, StoreCmd::Hubs(HubsCmd::Hold { lo, hi }))));
            }
        } else {
            self.hold.forget();
        }
        if let Some(row) = self.rest_row(engine).filter(|row| *row < self.rows.len() && !self.free) {
            self.grid.scroll_target = self.rest_scroll_of(row);
        }
        self.grid
            .scroll_y
            .step(self.grid.scroll_target, K_SCROLL, dt);
        self.layout_grid();
    }

    /// The two screen-specific answers the hold hint needs (`ui::hold_hint`, "Adopting it"): which
    /// SHELF TILE focus is resting on (`None` for the tab strip, the hero, a linked heading, a
    /// covered page — a menu or modal is up — or the plaintext question), and whether everything
    /// under it has stopped moving. The press clock is passed straight through.
    fn hint_input<H: HomeLike>(&self, cx: &Cx<'_, H>, snap_moving: bool) -> HintInput {
        let tile = cx.focus.current.filter(|key| key.entry == self.entry);
        let focused = tile
            .filter(|key| !matches!(self.locate(key.elem), Some(Located::SeeMore(_))))
            .and_then(|key| self.focused_grid(Some(key)).map(|at| (key.elem, at)));
        let Some((elem, (row, col))) = focused.filter(|_| !self.covered && !self.plaintext_alert.is_open())
        else {
            return HintInput::default();
        };
        let count = self.rows.get(row).map_or(0, |r| r.elems.len());
        let glide = self
            .grid
            .shelves
            .get(row)
            .map_or(0.0, |shelf| shelf.settle_lag(count, col));
        // The screenshot pipeline pins every free-running, time-driven animation (`stillclock`,
        // `motion::phase_clocks_held`): a hint that stands up 1.5 s after a scene settles is one,
        // and would put itself into every documentation figure that rests on a card. A real hold
        // is input, not a clock, so it is not pinned.
        let settled = !snap_moving
            && !plx_machine::motion::phase_clocks_held()
            && (self.snap.pos >= 0.5 || self.holds_page(row))
            && self.visible_activation.is_none()
            && glide.abs() < HINT_REST_PX
            && (self.grid.scroll_y.pos - self.grid.scroll_target).abs() < HINT_REST_PX;
        HintInput::new(Some(elem), settled, cx.press.held_ms)
    }

    fn tick<H: HomeLike>(&mut self, t: Tick, cx: &Cx<'_, H>, fx: &mut Effects<'_, H>) {
        let dt = t.dt();
        self.sync_catalog(cx);
        let view = H::hubs(cx);
        // A flip or an addressed command moves the carousel between publications, and
        // `sync_catalog` only reconciles on a new one: note where the hero stands every tick.
        if let Some(index) = self.carousel.as_ref().and_then(|id| {
            (0..view.hero_count()).find(|&i| view.hero(i).is_some_and(|h| Self::same_item(h.item, id)))
        }) {
            self.anchor_carousel(view, index);
        }
        // Home opens on the first row (Continue Watching) with its backdrop and
        // header; the hero group seats only the status read-out's lone action.
        let cta_available = !self.rows.is_empty() || self.hero_len(view) > 0;
        if cta_available
            && !self.cta_available
            && !self.strip_chosen
            && cx
                .focus
                .current
                .is_none_or(|key| key.elem >= plx_ui::dispatch::STRIP_BASE)
        {
            let target = self.rows.first().map_or(
                FocusTarget::ContainerGroup(HERO_GROUP),
                |row| FocusTarget::ContainerGroup(row.group),
            );
            self.reseat(target, cx, fx);
        }
        self.cta_available = cta_available;
        // The grid page IS the page: pinned at the dive's end whenever rows stand,
        // back at the status read-out's place only while there are none.
        if self.rows.is_empty() {
            self.snap_target = 0.0;
            self.snap.jump(0.0);
        } else {
            self.snap_target = 1.0;
        }
        let facts = H::clock_facts(cx);
        let current = facts.and_then(|facts| facts.current_machine());
        // `|` not `||`: both watches must re-read.
        if self.plaintext.refresh(&H::screen_inputs(cx).grants.offers, current, Near::First) | self.clock.refresh(facts, current) {
            fx.invalidate(Provenance::Landing(fx.from()));
        }
        let live_stamp = if self.rows.iter().any(|r| is_live_hub(&r.identity)) {
            live_clock_stamp(H::home_livetv(cx), H::home_wall(cx))
        } else {
            0
        };
        if live_stamp != self.live_clock_stamp {
            self.live_clock_stamp = live_stamp;
            fx.invalidate(Provenance::Input);
        }
        if self.plaintext_alert.is_open()
            && !(status_read(view).is_some_and(|(_, kind, _)| kind == StatusKind::Failed)
                && self.plaintext_alert.subject() == self.plaintext.verdict().map(|v| v.machine_id.as_str())
                && plaintext_question::asks(self.plaintext.verdict()))
        {
            // the read-out it was asked from is gone, or no longer asks about that server
            self.plaintext_alert.withdraw();
        }
        self.plaintext_alert.update(dt);
        self.exit_prompt.update(dt);
        self.status_ms = (self.status_ms + dt * 1000.0)
            % (plx_ui::widgets::Spinner::PERIOD_MS as f32 * 1000.0);
        self.hero_flip_cd = (self.hero_flip_cd - dt).max(0.0);
        if self.outgoing.is_some() {
            self.hero_slide.step(1.0, K_SLIDE, dt);
            if (1.0 - self.hero_slide.pos).abs() * SCR_W < HERO_SLIDE_REST_PX {
                self.hero_slide.jump(1.0);
                self.outgoing = None;
            }
        }
        if self.outgoing.is_none() {
            self.tint.arrived();
        }
        self.tint.step(dt);
        // No carousel, no auto-advance (owner, 2026-12-15): the countdown
        // field stays for page memory/canon, held at its full length.
        self.restart_hero_countdown();
        let snap_to = pinned_snap(self.snap_target, self.rows.len());
        self.snap.step(snap_to, K_SNAP, dt);
        // A dive that has arrived is LANDED on its target (`Spring::land`), as the art and the wash
        // are: `step` parks it one ulp off with a velocity of ~1e-44 and keeps it there, and the
        // backdrop is named (`Backdrop::ground_key`) only while the dive's velocity is exactly 0.
        self.snap.land(snap_to, dt);
        // ONE answer for "is the dive still running", read by the present gate below. See
        // `SNAP_REST_POS`/`SNAP_REST_VEL` for why both terms are needed.
        let snap_moving = (self.snap.pos - self.snap_target).abs() > SNAP_REST_POS
            || self.snap.vel.abs() > SNAP_REST_VEL;
        let engine_on_grid = self.focused_loc(cx.focus.current).is_some_and(|loc| self.on_grid_page(loc));
        let picture_is_grid = self.snap.pos >= 0.5;
        if engine_on_grid == picture_is_grid {
            self.visible_activation = None;
        }
        let visible_focus = self.visible_focus(cx.focus.current);
        let hero_focus = match self.focused_loc(visible_focus) {
            Some(Located::Hero(i)) if status_read(view).is_none() => Some(i),
            _ => None,
        };
        // decorative: an in-place scale of the focused control, no layout — must not hold the
        // page-freeze snapshot (`idle::decorative`)
        plx_machine::motion::report::decorative(|| self.hero_pop.step(hero_focus, dt));
        // The bookmark disc: the title it is for (read by the application's feed) and its flip.
        // No hero action row, so no bookmark disc to feed.
        self.disc.shown = None;
        self.disc.step(dt);
        let visible_cx: Cx<'_, H> = Cx {
            views: cx.views,
            tick: cx.tick,
            measure: cx.measure,
            press: cx.press,
            modal: cx.modal,
            page_image: cx.page_image,
            hold_hint: cx.hold_hint,
            focus: plx_machine::machine::FocusRead {
                current: visible_focus,
            ..Default::default() },
            owner: cx.owner,
        };
        self.update_grid(view, &visible_cx, cx.focus.current, fx, t);

        let grid_item = self
            .focused_grid(visible_focus)
            .and_then(|(r, c)| self.item_at(view, r, c));
        let focus_loc = self.focused_loc(visible_focus);
        let preview = self.preview_focus(view, focus_loc);
        if let (Some(item), Some(Located::Item(row, _))) = (preview, focus_loc) {
            self.header_item = Some((item.sid, item.rk.clone()));
            self.header_in_deck = self.rows.get(row)
                .is_some_and(|r| r.identity == HomeHubIdentity::ContinueWatching);
            self.play_return = visible_focus.map(|key| key.elem);
        }
        // Under a cover (the item menu over a card) focus is the surface's, not the shelf's:
        // the preview stands as it was, so the host picture the glass freezes does not swap
        // back to the carousel behind the menu.
        let grid_item = grid_item.or_else(|| self.covered.then(|| {
            self.preview_art.as_ref().and_then(|id| self.item_by_identity(view, id))
        }).flatten());
        let (displayed, displayed_id, outgoing) = self.backdrop_display(view, focus_loc);
        let preview_backdrop = preview.is_some() || self.preview_art.is_some();
        let dwelled = self.backdrop.update(
            displayed,
            outgoing,
            grid_item,
            displayed_id.as_ref(),
            self.snap.pos,
            preview_backdrop,
            dt,
            t.ms,
        );
        // The preview's backdrop follows the dwell; leaving the shelves returns it to the
        // carousel at once. A switch is a picture change the gate must present even if every
        // spring has settled.
        let want_art = if self.covered {
            self.preview_art.clone()
        } else {
            match preview {
                Some(item) if dwelled => Some((item.sid, item.rk.clone())),
                // Before the dwell, and after focus leaves for the strip, the
                // standing backdrop stays: nothing replaces it but the next dwell.
                _ => self.preview_art.clone(),
            }
        };
        if want_art != self.preview_art {
            self.preview_art = want_art;
            fx.invalidate(Provenance::Input);
        }
        self.preview_fade.step(dt);
        self.prefetch(view, preview);
        let hint = self.hint_input(cx, snap_moving);
        if let Some(event) = self.hold_hint.step(hint, t.ms, dt, &mut |ev| fx.note(ev), cx.hold_hint, cx.modal) {
            fx.push(Fx::HoldHint(event));
        }

        let moving = self.outgoing.is_some()
            || snap_moving
            || matches!(status_read(view), Some((_, StatusKind::Working, _)));
        if moving {
            fx.note(PresentEvent::Motion);
        }
        // Route-owned work is queued only after this read-only step has completed.
        fx.push(Fx::App(AppFx::StoreWork(StoreWork::Hubs)));
        fx.push(Fx::App(AppFx::StoreWork(StoreWork::BrowseDiscovery)));
    }

    /// **The billboard's neighbours are HELD, not hoped for.** Both backdrops a flip can land on
    /// (the carousel's ±[`HERO_PREFETCH`] slots, wrapping) are asked for through the DRAW path every
    /// frame the billboard is up — from the moment an index is shown, busy pipeline or not, and
    /// through the slide, so a flip re-arms its new neighbours on the flip itself. One mechanism
    /// for the manual flip and the auto-advance alike: both call [`Self::flip`], and both land on
    /// whatever this made resident.
    ///
    /// Why a draw probe and not a `warm`: a warm is speculation the source may drop — it runs only
    /// into an idle pipeline, takes LRU age 0 (the FIRST victim of the next miss, so the two
    /// neighbours and their logos evicted one another in a full store), and a warm never revives a
    /// slot the render cache released. That was the manual-flip blink (owner report 2026-09-30):
    /// a press within a second or so of the last flip found its backdrop not even requested, the
    /// outgoing art slid off over the flat ground and the new one faded in afterwards, while the
    /// 8 s countdown always gave the warm time to land. A probe is demand — LRU-touched,
    /// evict-protected, re-armed after a release — and still goes through the source's queue and
    /// the frame's upload [`Budget`] like every other picture. Its cost is the two neighbours'
    /// residency (≈7.4 MB of the 44 MB ceiling) while Home's billboard is up.
    ///
    /// The neighbours' clearLogos stay speculative: a late logo is a small pop, not a blank panel.
    fn prefetch(&self, _view: HubsView<'_>, preview: Option<&PmsMovie>) {
        // No carousel neighbours to hold. The preview's clearLogo is warmed while
        // the source is idle: its title is the one on screen, and a late logo pops
        // over the typed fallback.
        if let Some(item) = preview.filter(|_| plx_ui::tex::source_idle()) {
            let _ = plx_ui::tex::logo_warm(item.sid.raw(), hero_logo_source(item));
        }
    }

    fn request_for_strip(elem: u32) -> Option<HomeReq> {
        Some(match elem {
            STRIP_HOME_ELEM => HomeReq::Tab(HomeTab::Home),
            STRIP_MOVIES_ELEM => HomeReq::Tab(HomeTab::Movies),
            STRIP_SHOWS_ELEM => HomeReq::Tab(HomeTab::Shows),
            STRIP_SEARCH_ELEM => HomeReq::Tab(HomeTab::Search),
            STRIP_WATCHLIST_ELEM => HomeReq::Tab(HomeTab::Watchlist),
            STRIP_LIVETV_ELEM => HomeReq::Tab(HomeTab::LiveTv),
            STRIP_ACCOUNT_ELEM => HomeReq::Account,
            _ => return None,
        })
    }

    fn reseat<H: HomeLike>(&mut self, focus: FocusTarget<u32>, cx: &Cx<'_, H>, fx: &mut Effects<'_, H>) {
        // Enter is queued behind this frame's Tick. Consume the CTA availability observed by
        // this seating request now, so that Tick cannot queue an implicit initial Hero seat
        // over the accepted target while the engine still holds its previous focus.
        self.cta_available = !self.rows.is_empty() || self.hero_len(H::hubs(cx)) > 0;
        fx.push(Fx::Deliver(
            MachineId::Instance(self.instance),
            Delivery::Screen(ScreenEvent::Enter(Enter::Fresh { focus })),
        ));
    }

    /// **The card the item menu may open on for the ENGINE's `focus`**: a focused card of the grid
    /// page, or of the Continue Watching row ([`Self::holds_page`]), which stands in view on the
    /// hero's page too, so the page is at rest on the hero while it holds focus. A shelf card at the
    /// hero's rest is not one: its shelf is off the screen. The ONE rule for the hold
    /// ([`Self::emit_item_menu`]) and for the boot trigger's pre-check
    /// ([`Self::item_menu_reachable`]); the trigger asked `strip_reachable` (the page is at the
    /// hero) instead, which is true for the whole of the Continue Watching row's stay on the hero's
    /// page, so it never opened the menu there.
    fn item_menu_card(&self, focus: Option<FocusKey<u32>>) -> Option<(usize, usize)> {
        // The "Xem thêm" tile is no item: no menu opens on it.
        if matches!(self.focused_loc(focus), Some(Located::SeeMore(_))) {
            return None;
        }
        self.focused_grid(focus)
            .filter(|&(row, _)| self.snap.pos >= 0.5 || self.holds_page(row))
    }

    /// Is a card focused that the item menu may open on now ([`Self::item_menu_card`])? The
    /// `plxnative-itemmenu` boot trigger's question, so that it queues the command only when this
    /// page would answer it.
    pub fn item_menu_reachable(&self, focus: Option<FocusKey<u32>>) -> bool {
        self.item_menu_card(focus).is_some()
    }

    fn emit_item_menu<H: HomeLike>(&self, cx: &Cx<'_, H>, fx: &mut Effects<'_, H>) -> Handled {
        let Some((row, col)) = self.item_menu_card(cx.focus.current) else {
            return Handled::No;
        };
        let Some(item) = self.item_at(H::hubs(cx), row, col) else {
            return Handled::No;
        };
        // A channel has no item menu: it is no library item (`KIND_LIVE_CHANNEL`).
        if item.rk.is_empty() || plx_data::livetv::live_channel_of(item).is_some() {
            return Handled::No;
        }
        fx.push(Fx::App(AppFx::Home(HomeReq::ItemMenu {
            sid: item.sid,
            rk: item.rk.clone(),
        })));
        fx.invalidate(Provenance::Input);
        Handled::Yes
    }

    fn command<H: HomeLike>(
        &mut self,
        command: HomeCmd,
        cx: &Cx<'_, H>,
        fx: &mut Effects<'_, H>,
    ) -> Handled {
        match command {
            HomeCmd::FocusGrid { row, col } => {
                let Some(key) = self.dev_focus_key(row, col, cx) else {
                    return Handled::No;
                };
                self.reseat(FocusTarget::Elem(key), cx, fx);
            }
            HomeCmd::Hero => {
                // The Home pill seats the first row now (Continue Watching), the
                // place the strip's DOWN link goes; no hero row exists to seat.
                self.strip_chosen = false;
                let target = self.rows.first().map_or(
                    FocusTarget::ContainerGroup(HERO_GROUP),
                    |row| FocusTarget::ContainerGroup(row.group),
                );
                self.reseat(target, cx, fx);
            }
            HomeCmd::FocusStrip(tab) => {
                let elem = match tab {
                    HomeTab::Home => STRIP_HOME_ELEM,
                    HomeTab::Movies => STRIP_MOVIES_ELEM,
                    HomeTab::Shows => STRIP_SHOWS_ELEM,
                    HomeTab::Search => STRIP_SEARCH_ELEM,
                    HomeTab::Watchlist => STRIP_WATCHLIST_ELEM,
                    HomeTab::LiveTv => STRIP_LIVETV_ELEM,
                };
                self.strip_chosen = true;
                self.reseat(
                    FocusTarget::Elem(FocusKey {
                        entry: self.entry,
                        elem,
                    }),
                    cx,
                    fx,
                );
            }
            HomeCmd::Flip(direction) => {
                if direction == 0 || !self.flip(H::hubs(cx), direction.signum(), &cx.press) {
                    return Handled::No;
                }
                fx.invalidate(Provenance::Input);
            }
            HomeCmd::SelectHero(index) | HomeCmd::PinHero(index) => {
                // No carousel to select or pin.
                let _ = index;
                return Handled::No;
                #[allow(unreachable_code)]
                let view = H::hubs(cx);
                if view.hero_count() == 0 {
                    return Handled::No;
                }
                let index = (index.max(0) as usize).min(view.hero_count() - 1);
                let Some(hero) = view.hero(index) else {
                    return Handled::No;
                };
                let Some(identity) = Self::identity_of(hero.item) else {
                    return Handled::No;
                };
                self.carousel = Some(identity);
                self.outgoing = None;
                self.hero_slide.jump(1.0);
                if matches!(command, HomeCmd::PinHero(_)) {
                    self.hero_pinned = true;
                    plx_base::eventlog::log(&format!("home: hero pinned at slot {index}"));
                }
                fx.invalidate(Provenance::Input);
            }
            HomeCmd::ItemMenu => return self.emit_item_menu(cx, fx),
        }
        Handled::Yes
    }

    fn activate<H: HomeLike>(&mut self, elem: u32, cx: &Cx<'_, H>, fx: &mut Effects<'_, H>) {
        if elem == STRIP_SCAN_ELEM {
            fx.push(Fx::App(AppFx::Loop(LoopReq::ScanLibraries)));
            return;
        }
        if let Some(req) = Self::request_for_strip(elem) {
            fx.push(Fx::App(AppFx::Home(req)));
            return;
        }
        let view = H::hubs(cx);
        if status_read(view).is_some_and(|(_, kind, _)| kind == StatusKind::Failed)
            && elem == HERO_PLAY_ELEM
            && plaintext_question::asks(self.plaintext.verdict())
        {
            // The server is on this network and only answers without encryption: *Connect*
            // asks the shared question rather than retrying what cannot succeed.
            if let Some(v) = self.plaintext.verdict() {
                let machine = v.machine_id.clone();
                let sid = plx_plex::plex::id_of_machine(&machine);
                self.plaintext_alert.open(&machine, sid, MachineId::Instance(self.instance), fx);
                fx.invalidate(Provenance::Input);
            }
            return;
        }
        if status_read(view).is_some() && elem == HERO_PLAY_ELEM {
            fx.push(Fx::App(AppFx::Store(
                StoreId::Hubs,
                StoreCmd::Hubs(HubsCmd::Retry),
            )));
            return;
        }
        let elem = self.activation_elem(elem);
        let Some(located) = self.locate(elem) else {
            return;
        };
        // The header's lone Play is the only hero control left; a scripted
        // press on the old Info/disc seats does nothing.
        if matches!(located, Located::Hero(1..)) && status_read(view).is_none() {
            return;
        }
        let (item, req) = match located {
            Located::Hero(0) => {
                // The header Play button: the title the header names (the
                // focused card, or the standing one while Play/strip holds
                // focus), resumed at once into clean playback.
                // Play stands only in Continue Watching: a press where it
                // does not stand plays nothing.
                let Some(item) = self.play_item(view) else {
                    return;
                };
                let resume_ns = plx_data::metadata::resume_ns(item.resume_ms, item.dur_ns / 1_000_000);
                (
                    item,
                    HomeReq::Play {
                        sid: item.sid,
                        rk: item.rk.clone(),
                        resume_ns,
                        clean: true,
                    },
                )
            }
            Located::Hero(1) => {
                let Some(item) = self.selected_hero(view).map(|h| h.item) else {
                    return;
                };
                (
                    item,
                    HomeReq::Detail {
                        sid: item.sid,
                        rk: item.rk.clone(),
                    },
                )
            }
            Located::Hero(2) => {
                // The bookmark disc: the item menu's own write, identity captured here. The app
                // queues it on the Watchlist store, which flips the face at once and puts it back
                // if plex.tv refuses (`app::input::apply_item_action`).
                if let Some(sel) = self.selected_hero(view) {
                    if let Some(act) = self.disc.press(sel.item) {
                        fx.push(Fx::App(AppFx::ItemMenu(crate::registry::ItemMenuReq {
                            act, sid: sel.item.sid, item: None, season: None, loaded_episode: false, from_home: true,
                        })));
                    }
                }
                return;
            }
            Located::Hero(_) => return,
            Located::Heading(row) => {
                // OK on a linked heading opens the collection it names. BACK from that page
                // returns here: the heading is an ordinary engine key the return state restores.
                if let Some(link) = self.linked(row) {
                    fx.push(Fx::App(AppFx::Content(ContentReq::Push(ContentArg::Collection(
                        link.clone(),
                    )))));
                }
                return;
            }
            Located::SeeMore(row) => {
                // OK on the tile opens the full listing behind the row, by its route.
                match self.rows.get(row).and_then(|r| r.see_more.clone()) {
                    Some(SeeMoreDest::Collection(link)) => {
                        fx.push(Fx::App(AppFx::Content(ContentReq::Push(
                            ContentArg::Collection(link),
                        ))));
                    }
                    Some(SeeMoreDest::LiveTv) => {
                        fx.push(Fx::App(AppFx::Home(HomeReq::Tab(HomeTab::LiveTv))));
                    }
                    Some(SeeMoreDest::Library { sid, section, recent, country }) => {
                        fx.push(Fx::App(AppFx::Home(HomeReq::SeeMore {
                            sid, section, recent, country,
                        })));
                    }
                    None => {}
                }
                return;
            }
            Located::Item(row, col) => {
                let Some(item) = self.item_at(view, row, col) else {
                    return;
                };
                // A channel tunes: the typed play is the whole request, and no Home request goes with it.
                if let Some((dvr, channel)) = plx_data::livetv::live_channel_of(item) {
                    fx.push(Fx::App(AppFx::Content(ContentReq::Play {
                        play: PlayIntent::Live {
                            sid: item.sid,
                            dvr: dvr.to_owned(),
                            channel: channel.to_owned(),
                            title: plx_data::livetv::channel_name_of(item).unwrap_or(&item.title).to_owned(),
                        },
                        resume_ns: 0,
                    })));
                    return;
                }
                if self
                    .rows
                    .get(row)
                    .is_some_and(|h| h.identity == HomeHubIdentity::ContinueWatching)
                    && H::screen_inputs(cx).preference::<plx_plex::plex::session::DeckPressPref>().press_plays()
                {
                    let resume_ns =
                        plx_data::metadata::resume_ns(item.resume_ms, item.dur_ns / 1_000_000);
                    (
                        item,
                        HomeReq::Play {
                            sid: item.sid,
                            rk: item.rk.clone(),
                            resume_ns,
                            clean: false,
                        },
                    )
                } else {
                    (
                        item,
                        HomeReq::Detail {
                            sid: item.sid,
                            rk: item.rk.clone(),
                        },
                    )
                }
            }
        };
        if !item.rk.is_empty() {
            fx.push(Fx::App(AppFx::Home(req)));
        }
    }

    fn draw_page<H: HomeLike>(&mut self, f: &mut DrawFrame<'_, '_, H>) {
        plx_gfx::gfx::frame_clear(theme::CLEAR_RGB.0, theme::CLEAR_RGB.1, theme::CLEAR_RGB.2);
        let view = H::hubs(f.cx);
        let visible_focus = self.visible_focus(f.focus.current);
        let env = self.env(0.0);
        let focus = self.focused_loc(visible_focus);
        let p = f.painter.alpha(f.page_alpha);
        let slide = self.slide_offsets();
        // Re-bind the art to the heroes `slide` is about: an event delivered after this frame's
        // `Tick` (a manual flip) has changed them since `update` ran (`Backdrop::bind`).
        let (displayed, displayed_id, outgoing) = self.backdrop_display(view, focus);
        let preview_backdrop = self.preview_focus(view, focus).is_some()
            || self.preview_art.is_some();
        self.backdrop.bind(displayed, outgoing, displayed_id.as_ref(), self.snap.pos, preview_backdrop);
        // The preview copy crossfades from the card it last named; reconcile here,
        // where the draw reads focus, so an event behind the tick cannot pop it.
        let preview_item = self.header_item_for(view, focus);
        self.preview_fade.note(preview_item);
        let shade = self.backdrop_shade(&env);
        plx_ui::profile::phase("hm.backdrop", || {
            self.backdrop.draw(p, &env, slide, shade, self.dive_rests())
        });
        if env.hero_a > 0.01 {
            plx_ui::profile::phase("hm.hero", || {
                self.draw_hero(
                    view,
                    &env,
                    p.alpha(env.hero_a),
                    f.page_alpha,
                    focus,
                    f.measure,
                    f.press,
                )
            });
        }
        plx_ui::profile::phase("hm.grid", || {
            let heading = self.focused_heading(visible_focus);
            self.draw_grid(f, view, &env, p, heading)
        });
        plx_ui::profile::phase("hm.badges", || self.draw_poster_badges(f, view, &env, p, false));
        plx_ui::profile::phase("hm.dim", || self.draw_dim_overlay(f, view, &env, p));
        plx_ui::profile::phase("hm.preview", || {
            self.draw_preview_header(view, &env, p, focus, f.measure, f.press)
        });
        plx_ui::profile::phase("hm.status", || self.draw_status(view, &env, p, focus));
        plx_ui::testpat::underlay(p);
        plx_ui::testpat::draw(p);
        // A standing note, never a target: drawn over the page, records no stop and no hit rect.
        self.hold_hint.draw(p, f.measure);
        if !self.plaintext_alert.visible() && !self.exit_prompt.visible() {
            // the question owns the pointer while it is up; nothing under it is a target
            self.record_stops(f, view);
        }
        self.plaintext_alert.draw(f, self.entry);
        self.exit_prompt.draw(f, self.entry);
    }

    /// **The shelf fade of THIS frame** (owner's board CW-13 v2): the hero photograph darkened across
    /// the whole shelf, full width, to near-black at the Continue Watching row's caption line
    /// ([`plx_ui::landing_hero::shelf_fade`]), so the captions, which stand on the backdrop with no
    /// plate, read over any photograph. It starts at the first shelf's live tile top (the page rides
    /// the dive, and so does the fade) and is the hero's own: `hero_a` fades it out with the hero.
    fn shelf_fade(&self, k: f32, sp: f32, preview: bool) -> plx_ui::widgets::WashRamp {
        let first_top = self.grid.shelves.first().map_or(SHELF_TOP, |shelf| shelf.base_y() + CARD_DY);
        // On the grid page the fade anchors to the FOCUSED shelf's rest line, not the
        // first shelf scrolled off the top (whose ramp would blacken the whole header).
        let tiles_top = if preview {
            first_top + (PREVIEW_REST_Y + CARD_DY - first_top) * sp.clamp(0.0, 1.0)
        } else {
            first_top
        };
        shelf_fade(tiles_top, k)
    }

    /// **The backdrop's shade of THIS frame**: the fixed left shade joined with the shelf fade, the
    /// hero's own (`None` once the hero has faded out). One place builds it, for the draw and for the
    /// name the backdrop's cached picture is looked up by (`Backdrop::ground_key`).
    fn backdrop_shade(&self, env: &Env) -> Option<plx_ui::widgets::WashScrim> {
        let art_a = reveal(self.backdrop.tex.0, &self.backdrop.art)
            .max(reveal(self.backdrop.outgoing_tex.0, &self.backdrop.outgoing_art));
        let k = backdrop_shade_k(env.hero_a, art_a, self.backdrop.preview);
        // The tint is the displayed film's dominant colour, EASED between films
        // (`ShadeInk`): read straight off the new item it recoloured in one frame
        // over a picture still dissolving from the old one.
        let ink = self.backdrop.ink.ink();
        (k > 0.01).then(|| home_shade(self.shelf_fade(k, env.sp, self.backdrop.preview), k, ink))
    }

    /// **The focus preview's copy, crossfading between cards by alpha only**
    /// ([`PreviewFade`]): the outgoing card's title/metadata/badges/synopsis fade
    /// out at the fixed ladder's places while the incoming card's fade in over
    /// them. No transform on text, ever — movement is what read as shaking.
    fn draw_preview_content(&self, view: HubsView<'_>, p: Painter, item: &PmsMovie, measure: &dyn Measure) {
        let (previous, prev_a, cur_a) = self.preview_fade.alphas(item);
        if let Some(prev) = previous.filter(|_| prev_a > 0.01)
            .and_then(|id| self.item_by_identity(view, id))
        {
            hero_content(prev, p.alpha(prev_a), 0.0, measure);
        }
        if cur_a > 0.01 {
            hero_content(item, p.alpha(cur_a), 0.0, measure);
        }
    }

    fn draw_hero(
        &self,
        view: HubsView<'_>,
        _env: &Env,
        p: Painter,
        _page_alpha: f32,
        focus: Option<Located>,
        measure: &dyn Measure,
        _press_scale: plx_machine::machine::PressRead<u32>,
    ) {
        // The fading-in half of the header crossfade while the page arrives from
        // the status read-out: the focused poster's copy and its Play pill, and
        // nothing else. No carousel content or pager (owner, 2026-12-15).
        if status_read(view).is_some() {
            return;
        }
        let preview = self.header_item_for(view, focus);
        if let Some(item) = preview {
            self.draw_preview_content(view, p, item, measure);
            self.draw_play_button(view, item, _env, p, focus, measure, _press_scale);
        }
    }

    /// **Rating pills on the posters**: each visible card's provider scores
    /// ([`poster_rating_badges`]) as small dark pills along the poster's foot, drawn over
    /// the shelves (the focused tile's glow included) and under the preview header, which
    /// covers the shelves resting above the focused one. Cards with no score the server
    /// sent draw nothing.
    fn draw_poster_badges<H: HomeLike>(&self, f: &DrawFrame<'_, '_, H>, view: HubsView<'_>, env: &Env, p: Painter, focused_only: bool) {
        // Owner's locked proportions (2026-12-15): pill 71x29 at poster width
        // 250, radius 7, tight frame, content scaled up with the frame.
        const PILL_GAP: f32 = 6.0;
        const INSET: f32 = 6.0;
        let focused_row = self.focused_row(self.visible_focus(f.focus.current));
        // Badges ride their posters under the sticky header, never over it.
        let p = if env.sp > 0.02 {
            p.clipped(Rect::new(0.0, GRID_CLIP_Y, SCR_W, SCR_H - GRID_CLIP_Y))
        } else { p };
        for row in 0..self.rows.len() {
            if !self.shelf_on_screen(row)
                || shelf_row_alpha_at(row, focused_row, env.sp, self.grid.base_y(row)) <= 0.01 {
                continue;
            }
            for (col, elem) in self.rows[row].elems.iter().enumerate() {
                if focused_only && self.selection_grid(self.visible_focus(f.focus.current)) != Some((row, col)) {
                    continue;
                }
                let Some(item) = self.item_at(view, row, col) else { continue };
                let badges = poster_rating_badges(item);
                if badges.is_empty() {
                    continue;
                }
                let Some(placed) = Focusable::<H>::place(self, elem, f.cx, At::Drawn) else { continue };
                let r = placed.rect;
                if r.x + r.w < 0.0 || r.x > SCR_W || r.y + r.h < plx_ui::widgets::TOP_BAR_BOTTOM || r.y > SCR_H {
                    continue;
                }
                // The group stands CENTRED on the poster's foot; a pill that would run
                // past the poster's edge drops off the end rather than shrinking.
                // Every pill the SAME width (owner, 2026-12-15); a group that
                // would run past the poster's edge drops pills off the end.
                let (mut cells, badge_h) = poster_pill_cells(&badges, f.measure);
                let avail = r.w - INSET * 2.0;
                let pill_w = POSTER_PILL_W;
                while cells.len() > 1
                    && pill_w * cells.len() as f32 + PILL_GAP * (cells.len() - 1) as f32 > avail {
                    cells.pop();
                }
                if pill_w > avail {
                    continue;
                }
                // Clustered centre group with small gaps (owner locked, 2026-12-15).
                let gap = 5.0;
                let total = pill_w * cells.len() as f32
                    + gap * cells.len().saturating_sub(1) as f32;
                // The pill group is FIXED-SIZE 1:1 content riding a tile whose
                // drawn rect scales/scrolls through fractional pixels: snap the
                // group origin to whole composited pixels (see
                // `poster_pill_origin`), so ground, ring, mark and value move
                // together in whole-pixel steps instead of the internally
                // snapped icon/glyphs stepping against a sub-pixel ground.
                let (mut x, y) = poster_pill_origin(r, total, INSET, p.dx(), p.dy());
                for (art, text, content_w) in &cells {
                    let pill = Rect::new(x, y, pill_w, POSTER_PILL_H);
                    p.rrect(pill, POSTER_PILL_RADIUS, POSTER_PILL_RADIUS, theme::POSTER_BADGE_BG);
                    p.rring(pill, POSTER_PILL_RADIUS, 1.5, theme::with_a(theme::TEXT_PRIMARY, 0.55));
                    // Content starts on a whole pixel too: the provider badge's
                    // ground then shares the origin its text/icon mask snap to.
                    let mut text_x = snap_px(x + (pill_w - content_w) * 0.5, p.dx());
                    if let Some(art) = art {
                        // The owner's mockup: [IMDb yellow badge] 8.3 | [gold-circle m]
                        // 88% | [tomato] 94%. The IMDb and TMDB badge grounds share
                        // ONE height (`badge_h`), snapped at the top so their inset
                        // from the pill border is the same on both.
                        use plx_data::metadata::RatingArt as A;
                        let badge_cy = snap_px(y + (POSTER_PILL_H - badge_h) * 0.5, p.dy())
                            + badge_h * 0.5;
                        let mark_cy = snap_px(y + (POSTER_PILL_H - POSTER_PILL_MARK_D) * 0.5, p.dy())
                            + POSTER_PILL_MARK_D * 0.5;
                        match art {
                            A::Imdb => {
                                text_x += plx_ui::widgets::imdb_badge(
                                    p, text_x, badge_cy, badge_h, f.measure) + POSTER_PILL_MARK_GAP;
                            }
                            A::Tmdb => {
                                text_x += plx_ui::widgets::tmdb_badge(
                                    p, text_x, badge_cy, badge_h, f.measure) + POSTER_PILL_MARK_GAP;
                            }
                            A::PopcornUpright | A::PopcornSpilled => {
                                plx_ui::widgets::audience_mark(p, text_x, mark_cy, POSTER_PILL_MARK_D);
                                text_x += POSTER_PILL_MARK_D + POSTER_PILL_MARK_GAP;
                            }
                            _ => {
                                for (mask, tint) in super::registry::captions::rating_mark(*art) {
                                    plx_ui::icons::draw(p, *mask,
                                        Rect::new(text_x, mark_cy - POSTER_PILL_MARK_D * 0.5,
                                            POSTER_PILL_MARK_D, POSTER_PILL_MARK_D), *tint);
                                }
                                if !super::registry::captions::rating_mark(*art).is_empty() {
                                    text_x += POSTER_PILL_MARK_D + POSTER_PILL_MARK_GAP;
                                }
                            }
                        }
                    }
                    plx_ui::label::Label::new(text.as_ptr(), POSTER_PILL_VALUE_SIZE, theme::TEXT_PRIMARY)
                        .bold()
                        .draw(p, Rect::new(text_x, y, x + pill_w - text_x, POSTER_PILL_H));
                    x += pill_w + gap;
                }
            }
        }
    }

    /// **The 20% dim over the shelves** (owner, 2026-12-15): on the grid page everything
    /// below the info header — posters and the background behind them — sits under a
    /// 20% black overlay so the focused poster pops; the header itself stays bright.
    /// The focused tile (and its rating pills) repaint over the dim.
    fn draw_dim_overlay<H: HomeLike>(&self, f: &mut DrawFrame<'_, '_, H>, view: HubsView<'_>, env: &Env, p: Painter) {
        let alpha = dim_alpha(
            self.focused_row(self.visible_focus(f.focus.current)).is_some(),
        );
        if alpha <= 0.01 {
            return;
        }
        p.rect(
            Rect::new(0.0, PREVIEW_REST_Y, SCR_W, SCR_H - PREVIEW_REST_Y),
            0.0,
            theme::scrim_black(alpha),
            theme::scrim_black(alpha),
            0.0,
        );
        if let Some((row, col)) = self.selection_grid(self.visible_focus(f.focus.current)) {
            if let (Some(shelf), Some(_)) = (self.grid.shelves.get(row), self.hub(view, row)) {
                let p = p.clipped(Rect::new(0.0, GRID_CLIP_Y, SCR_W, SCR_H - GRID_CLIP_Y));
                shelf.paint_focused_held(f, p, &self.cards_with(f.cx, view, row), self.section(row), Some(col));
            }
        }
        self.draw_poster_badges(f, view, env, p, true);
    }

    /// **The sticky focus-preview header**: on the grid page the hero (and its preview info)
    /// has faded out with the dive, so a card focused in ANY row — not just the one peeking
    /// under the billboard — shows its title, metadata and synopsis here instead, over a
    /// dominant-colour gradient of its own artwork, at the hero ladder's own place. It
    /// crossfades with the hero preview (`1 - hero_a` against the hero's `hero_a`, same
    /// content at the same place), so the dive never blanks the info. The focused shelf
    /// rests below it ([`PREVIEW_REST_Y`]); shelves above rest under the gradient. The
    /// gradient's ink is the backdrop shade's own eased ink ([`ShadeInk`]), dissolving
    /// with the art so a poster change never recolours it in one frame, and the
    /// gradient itself dithers (`Painter::grad4_dithered`): undithered, its slow ramp
    /// banded into horizontal treads that travelled as the ink changed. The text names
    /// the focused card at once, crossfading by alpha ([`PreviewFade`]), with the
    /// lone Play pill under the synopsis acting on that same title.
    fn draw_preview_header(&self, view: HubsView<'_>, env: &Env, p: Painter,
        focus: Option<Located>, measure: &dyn Measure,
        press: plx_machine::machine::PressRead<u32>) {
        let alpha = 1.0 - env.hero_a;
        if alpha <= 0.01 || self.slide_offsets().is_some() || status_read(view).is_some() {
            return;
        }
        // The focused poster, or the standing one while focus is on Play
        // or the strip.
        let preview = self.header_item_for(view, focus);
        let Some(item) = preview else { return };
        let ink = self.backdrop.ink.ink();
        let p = p.alpha(alpha);
        let top = theme::with_a(ink, PREVIEW_HEADER_INK_A);
        let bot = theme::with_a(ink, 0.0);
        p.grad4_dithered(
            Rect::new(0.0, 0.0, SCR_W, PREVIEW_REST_Y + theme::space::LG),
            [top, top, bot, bot],
        );
        self.draw_preview_content(view, p, item, measure);
        self.draw_play_button(view, item, env, p, focus, measure, press);
    }

    /// Whether `item` stands in the Continue Watching row — the only
    /// row the Play pill may stand for (owner, 2026-12-15).
    fn in_deck(&self, view: HubsView<'_>, item: &PmsMovie) -> bool {
        self.rows.iter()
            .position(|r| r.identity == HomeHubIdentity::ContinueWatching)
            .and_then(|row| self.hub(view, row))
            .is_some_and(|hub| hub.items.iter().any(|m| m.sid == item.sid && m.rk == item.rk))
    }

    /// The header's lone Play button (owner, 2026-12-15): the old slide's
    /// pill — play icon, remaining time while resuming, inline progress —
    /// standing alone under the synopsis for the title the header names,
    /// on Continue Watching ONLY; every row below it draws no pill.
    /// No bookmark, no Info, no dots. It crossfades with the header copy
    /// by the painter's alpha and never transforms except its focus pop.
    fn draw_play_button(&self, view: HubsView<'_>, item: &PmsMovie, env: &Env, p: Painter,
        focus: Option<Located>, measure: &dyn Measure,
        press: plx_machine::machine::PressRead<u32>) {
        let _ = focus;
        if self.play_item(view).is_none() { return; }
        // Crossfade with the header copy ([`PreviewFade`]): the outgoing
        // poster's pill (its remaining time, its width) fades out as the
        // incoming one's fades in, at the same fixed place.
        let (previous, prev_a, cur_a) = self.preview_fade.alphas(item);
        if let Some(prev) = previous.filter(|_| prev_a > 0.01)
            .and_then(|id| self.item_by_identity(view, id))
            .filter(|prev| Self::playable(prev) && self.in_deck(view, prev))
        {
            self.draw_play_pill(prev, env, p.alpha(prev_a), measure, press);
        }
        if cur_a > 0.01 && Self::playable(item) && self.in_deck(view, item) {
            self.draw_play_pill(item, env, p.alpha(cur_a), measure, press);
        }
    }

    fn draw_play_pill(&self, item: &PmsMovie, env: &Env, p: Painter,
        measure: &dyn Measure, press: plx_machine::machine::PressRead<u32>) {
        let (label, progress) = hero_action(item);
        let pill = play_rect(measure, &label, progress.is_some());
        let mut button = Button::new(label.as_ptr(), theme::size::BODY, pill)
            .icon(Icon::Play)
            .focus_mix(self.hero_pop.focus(0))
            .scale(self.hero_pop.scale_with(0, press));
        if let Some(progress) = progress {
            button = button.inline_progress(progress);
        }
        button.draw(env, p);
    }

    #[cfg(test)]
    fn draw_hero_actions(
        &self,
        hero: &PmsMovie,
        env: &Env,
        p: Painter,
        dx: f32,
        live: bool,
        page_alpha: f32,
        focus: Option<Located>,
        measure: &dyn Measure,
        press_scale: plx_machine::machine::PressRead<u32>,
    ) {
        let (label, progress) = hero_action(hero);
        let HeroRects { play: pill, disc, info } = hero_rects(measure, hero, &label, progress.is_some());
        if !on_axis(MARGIN_X + dx, info.x + info.w - MARGIN_X, SCR_W, 0.0) { return; }
        let row = Rect::new(pill.x + dx, pill.y, info.x + info.w - pill.x, pill.h);
        let reading = plx_gfx::gfx::sample_control_ground(
            [row.x, row.y, row.w, row.h],
            may_read_hero_ground(live, row, page_alpha),
        );
        if live && reading.is_some() {
            self.tint.read.set(reading);
        }
        let palette = self.tint.for_page(live).or(reading).map(ControlPalette::ambient).unwrap_or_default();
        let pop = |i| if live { self.hero_pop.scale_with(i, press_scale) } else { 1.0 };
        // The fill rides the lift spring (`CtlPop::focus`) so the plate cross-fades (and the ink flips) with the pop;
        // a frame drawn off the live row (a transition's snapshot) has no spring and reads the focus.
        let fill = |i| if live { self.hero_pop.focus(i) } else { f32::from(focus == Some(Located::Hero(i))) };
        let mut button = Button::new(label.as_ptr(), theme::size::BODY, pill)
            .icon(Icon::Play)
            .focus_mix(fill(0))
            .palette(palette)
            .scale(pop(0));
        if let Some(progress) = progress {
            button = button.inline_progress(progress);
        }
        button.draw(env, p);
        if let Some((rect, hex)) = disc.zip(disc_hex(hero)) {
            // At either rest the plain face; only a flip in flight layers the fill.
            let (icon, mid) = plx_appkit::watchlist_disc::paint(self.disc.progress(hex));
            let mut button = CircleButton::new(c"".as_ptr())
                .icon(icon)
                .at(rect.x, rect.y)
                .focus_mix(fill(2))
                .palette(palette)
                .scale(pop(2));
            if let Some(frame) = mid {
                button = button.icon_fill(plx_appkit::watchlist_disc::face_icon(plx_appkit::watchlist_disc::Face::Filled), frame.fill, frame.ribbon_dy);
            }
            button.draw(env, p);
        }
        CircleButton::new(c"".as_ptr())
            .icon(Icon::Info)
            .at(info.x, info.y)
            .focus_mix(fill(1))
            .palette(palette)
            .scale(pop(1))
            .draw(env, p);
    }

    /// Whether shelf `row` overlaps the screen vertically. The shelf spans from its heading's
    /// line — ABOVE the cards — to the bottom of its label band. Culling by the card rect alone
    /// left a heading already on screen undrawn until the first card pixel crossed the bottom
    /// edge, so it popped in mid-scroll.
    fn shelf_on_screen(&self, row: usize) -> bool {
        self.shelf_on_screen_dy(row, 0.0)
    }

    /// [`Self::shelf_on_screen`] at the row's drawn offset ([`shelf_peek_dy`]).
    fn shelf_on_screen_dy(&self, row: usize, dy: f32) -> bool {
        let base_y = self.grid.base_y(row) + dy;
        let top = heading_y(base_y, self.grid.lift(row));
        let bottom = base_y + self.row_style(row).h + self.grid.under_band(row);
        on_axis(top, bottom - top, SCR_H, 0.0)
    }

    fn draw_grid<H: HomeLike>(
        &self,
        f: &DrawFrame<'_, '_, H>,
        view: HubsView<'_>,
        env: &Env,
        p: Painter,
        heading: Option<usize>,
    ) {
        let focused_row = self.focused_row(self.visible_focus(f.focus.current)).or(heading);
        // Shelves scroll UNDER the sticky header: clipped below its copy and
        // Play pill, an incoming row emerges from under the header instead
        // of sliding over the title/synopsis (owner video, 2026-12-15).
        let p = if env.sp > 0.02 {
            p.clipped(Rect::new(0.0, GRID_CLIP_Y, SCR_W, SCR_H - GRID_CLIP_Y))
        } else { p };
        for row in 0..self.rows.len() {
            let row_alpha = shelf_row_alpha_at(row, focused_row, env.sp, self.grid.base_y(row));
            if row_alpha <= 0.01 {
                continue;
            }
            let p = p.alpha(row_alpha);
            let Some(hub) = self.hub(view, row) else {
                continue;
            };
            // The next row peeks: drawn pulled up so its heading and a poster
            // sliver stand at the bottom edge ([`shelf_peek_dy`]).
            let dy = shelf_peek_dy(self.grid.base_y(row), env.sp);
            if !self.shelf_on_screen_dy(row, dy) {
                continue;
            }
            let row_y = self.grid.base_y(row) + dy;
            let hy = heading_y(row_y, self.grid.lift(row));
            if ui_cards::heading_visible(p, hy) {
                // The heading rides the page under the chrome, which stays: it fades by where it is
                // DRAWN (`scroll_chrome`'s clearance, at the place the lift leaves it) and is gone
                // before it reaches the chip, so no ink of it ever stands over the chip's rows. The
                // focused row's heading rests whole: its drawn place is clear of the ramp.
                let alpha = row_alpha * env.sp * plx_ui::scroll_chrome::clearance_under_shown_chrome(hy);
                if let Some(linked) = self.heading_widget(view, row).filter(|_| env.sp > 0.02) {
                    let m = linked.measure(f.measure);
                    let focus_t = f32::from(heading == Some(row) && env.sp > 0.5);
                    linked.draw(
                        p.alpha(alpha),
                        MARGIN_X,
                        hy,
                        focus_t,
                        &m,
                        f.measure,
                    );
                } else if env.sp > 0.02 {
                    ui_cards::draw_heading(
                        p.alpha(alpha),
                        hub.title,
                        hub.source,
                        MARGIN_X,
                        hy,
                        f32::INFINITY,
                        f.measure,
                    );
                }
            }
            if let Some(shelf) = self.grid.shelves.get(row) {
                if shelf.has_ghosts() {
                    shelf.paint_ghosts(f, p, &self.ghost_source(shelf), self.section_dy(row, dy));
                }
                let held = self.selection_grid(self.visible_focus(f.focus.current))
                    .filter(|(r, _)| *r == row).map(|(_, col)| col);
                shelf.paint_resting_held(f, p, &self.cards_with(f.cx, view, row), self.section_dy(row, dy), held);
            }
        }
        // The selected tile after every row, so its glow overlaps the neighbouring rows.
        if let Some((row, col)) = self.selection_grid(self.visible_focus(f.focus.current)) {
            if let (Some(shelf), Some(_)) = (self.grid.shelves.get(row), self.hub(view, row)) {
                shelf.paint_focused_held(f, p, &self.cards_with(f.cx, view, row), self.section(row), Some(col));
            }
        }
    }

    /// Where row `row`'s tiles are drawn: the top of the tile (screen space), clipped under the top bar.
    fn section(&self, row: usize) -> SectionFrame {
        self.section_dy(row, 0.0)
    }

    /// [`Self::section`] at the row's drawn offset ([`shelf_peek_dy`], draw only:
    /// stops and placement keep the natural geometry).
    fn section_dy(&self, row: usize, dy: f32) -> SectionFrame {
        SectionFrame {
            y: self.grid.base_y(row) + dy + CARD_DY,
            clip: Rect::new(0.0, plx_ui::widgets::TOP_BAR_BOTTOM, SCR_W, SCR_H - plx_ui::widgets::TOP_BAR_BOTTOM),
            // what stands under this row's caption is the next shelf's heading, as it is drawn
            below_rise: self.grid.lift(row + 1),
        }
    }

    /// The cards `shelf`'s landing is fading out, in the order it names them.
    fn ghost_source(&self, shelf: &Shelf) -> GhostCards<'_> {
        GhostCards { cards: shelf.ghost_keys().map(|key| self.ghost_cards.get(&key)).collect() }
    }

    /// Row `row`'s cards as `cards::Shelf` reads them.
    fn cards<'a>(&'a self, view: HubsView<'a>, row: usize) -> HomeCards<'a, 'a, 'a> {
        HomeCards { paging: false, home: self, view, live: None, wall: None, row, hover: Hover::Focus }
    }

    /// Row `row`'s cards with live TV channel facts and wall clock from `cx`.
    fn cards_with<'s, 'v, 'l, H: HomeLike>(&'s self, cx: &Cx<'l, H>, view: HubsView<'v>, row: usize) -> HomeCards<'s, 'v, 'l> {
        HomeCards {
            paging: false,
            home: self,
            view,
            live: H::home_livetv(cx),
            wall: H::home_wall(cx),
            row,
            hover: Hover::Focus,
        }
    }

    /// The card of row `row` at listing position `listing` (the `<n>` of its id), when the row's
    /// window holds it: the element of the window index that `CardSource::global` maps to it.
    fn card_in_listing<H: HomeLike>(&self, view: HubsView<'_>, row: usize, listing: usize) -> Option<u32> {
        let at = ui_cards::card_window_index::<H, _>(&self.cards(view, row), listing)?;
        self.rows.get(row)?.elems.get(at).copied()
    }

    fn draw_status(&self, view: HubsView<'_>, env: &Env, p: Painter, focus: Option<Located>) {
        let Some(overlay) = status_overlay(view, &self.plaintext, &self.clock) else {
            return;
        };
        overlay
            .phase(self.status_ms as u32)
            .focused(focus == Some(Located::Hero(0)))
            .draw(env, p);
    }

    pub fn record_stops<H: HomeLike>(&self, f: &mut DrawFrame<'_, '_, H>, view: HubsView<'_>) {
        if !f.records_stops() { return; }
        let focus = f.focus.current;
        let (slots, hero_len) = self.hero_slots(view);
        // The Play pill stands in the header whenever its title can play
        // (and the status read-out's action in its place): it takes its
        // pointer stop whenever it is drawn.
        if hero_len > 0 {
            for &slot in &slots[..hero_len] {
                let elem = hero_elem(slot);
                let Some(placed) = Focusable::<H>::place(self, &elem, f.cx, At::Drawn) else {
                    continue;
                };
                f.stop(
                    f.painter,
                    Stop {
                        key: FocusKey {
                            entry: self.entry,
                            elem,
                        },
                        rect: placed.rect,
                        rest_rect: placed.rest_rect,
                        clip: placed.clip,
                        hover: Hover::Focus,
                        activate: Activate::Press,
                    },
                );
            }
        }
        // The shelves have stops under the hero too: the first one peeks under it, and a click on
        // a peeking card brings the page down to it (`reveal_press`). A hover there takes no focus
        // from the hero (`OnlyIfFocused`, `pointable` is false while the hero is up).
        {
            let hero_up = self.snap.pos < 0.5;
            let focused_row = self.focused_row(focus).filter(|_| !hero_up);
            for (row_index, row) in self.rows.iter().enumerate() {
                // Keep the whole focused row hoverable while vertical reveal is in flight.
                // Other partially visible rows must not steal focus as they pass the pointer.
                let row_focused = focused_row == Some(row_index);
                // A row off screen has nothing to hit; only the focused one keeps its stops.
                // On the grid page the other shelves are not drawn — except the next
                // row's peek ([`shelf_row_alpha`]), which is a signpost, not a target —
                // so they take no pointer stops either.
                if !row_focused && (focused_row.is_some() || !self.shelf_on_screen(row_index)) {
                    continue;
                }
                // Every tile of the row shares one y, so one answer says whether a pointer passing
                // over the row may take its focus: its posters stand clear of the top margin and
                // their upper part clears the bottom one ([`POINTER_REACH`]), which is what the shelf
                // below the focused one is at rest.
                let style = self.row_style(row_index);
                let rest = Rect::new(0.0, self.grid.base_y(row_index) + CARD_DY, style.w, style.h)
                    .scaled(style.focus_scale);
                let pointable = (!hero_up || self.holds_page(row_index)) && rest.y >= 40.0 && rest.y + rest.h * POINTER_REACH <= SCR_H - 20.0;
                let src = HomeCards {
                    hover: if pointable || row_focused { Hover::Focus } else { Hover::OnlyIfFocused },
                    ..self.cards_with(f.cx, view, row_index)
                };
                if let Some(shelf) = self.grid.shelves.get(row_index) {
                    shelf.record_stops(f, f.painter, &src, self.section(row_index));
                }
                // After the row's tiles, so a popped tile's glow never wins the heading's hit.
                if let (Some(heading), Some(rect)) = (
                    self.heading_widget(view, row_index),
                    self.heading_rect(view, row_index, f.measure, At::Drawn, focus),
                ) {
                    let visible = rect.y >= plx_ui::widgets::TOP_BAR_BOTTOM
                        && rect.y + rect.h <= SCR_H;
                    if visible {
                        heading.stop(f, rect, FocusKey { entry: self.entry, elem: heading_elem(row.group) });
                    }
                }
            }
        }
    }

    pub fn hero_item<'a, H: HomeLike>(&self, cx: &Cx<'a, H>) -> Option<&'a PmsMovie> {
        self.selected_hero(H::hubs(cx)).map(|h| h.item)
    }

    pub fn focused_item<'a, H: HomeLike>(
        &self,
        focus: Option<FocusKey<u32>>,
        cx: &Cx<'a, H>,
    ) -> Option<&'a PmsMovie> {
        let view = H::hubs(cx);
        match self.focused_loc(focus)? {
            Located::Hero(_) => self.header_item_for(view, Some(Located::Hero(0))),
            Located::Item(row, col) => self.item_at(view, row, col),
            Located::Heading(_) | Located::SeeMore(_) => None,
        }
    }

    pub fn grid_position<H: HomeLike>(
        &self,
        focus: Option<FocusKey<u32>>,
        _cx: &Cx<'_, H>,
    ) -> Option<(usize, usize)> {
        self.focused_grid(focus)
    }

    /// How many cards shelf `row` holds, once the catalog has projected it.
    #[cfg(feature = "devtriggers")]
    pub fn shelf_len(&self, row: usize) -> Option<usize> {
        self.rows.get(row).map(|projection| projection.row_len())
    }

    /// Every card's pop as the draw paints it, shelf by shelf (`focus` the engine's focus): what a route test
    /// reads to say a card the focus has left is at EXACT rest (see `World::card_pops`).
    #[cfg(any(test, feature = "test-support"))]
    pub fn probe_card_pops(&self, focus: Option<FocusKey<u32>>) -> Vec<Vec<f32>> {
        let at = self.selection_grid(focus);
        self.rows.iter().enumerate().map(|(row, projection)| {
            let col = at.filter(|&(r, _)| r == row).map(|(_, c)| c);
            let Some(shelf) = self.grid.shelves.get(row) else { return Vec::new() };
            (0..projection.row_len()).map(|i| shelf.drawn_pop(i, col)).collect()
        }).collect()
    }

    /// Diagnostic view of the actual animated state: snap, retained shelf offset,
    /// shelf velocity. No second motion owner or stored telemetry state.
    #[cfg(feature = "devtriggers")]
    pub fn motion_witness(&self, row: usize) -> Option<[f32; 3]> {
        self.rows.get(row)?;
        Some([self.snap.pos, self.grid.scroll_x(row), self.grid.shelves.get(row).map_or(0.0, Shelf::scroll_velocity)])
    }

    pub fn snap_target(&self) -> f32 {
        self.snap_target
    }

    /// Where the hero-to-grid dive actually IS this frame (`snap_target` is where it is going).
    /// The frame-drop line carries both, so a slow frame can be placed on the dive's curve.
    pub fn snap_pos(&self) -> f32 {
        self.snap.pos
    }

    pub fn focused_rect<H: HomeLike>(
        &self,
        focus: Option<FocusKey<u32>>,
        cx: &Cx<'_, H>,
        at: At,
    ) -> Option<Rect> {
        let key = focus.filter(|k| k.entry == self.entry)?;
        self.focused_grid(Some(key))?;
        Focusable::<H>::place(self, &key.elem, cx, at).map(|p| p.rect)
    }

    pub fn redraw_focused<H: HomeLike>(
        &self,
        f: &mut DrawFrame<'_, '_, H>,
        focus: Option<FocusKey<u32>>,
    ) {
        let Some(key) = focus.filter(|k| k.entry == self.entry) else {
            return;
        };
        let Some((row, _)) = self.focused_grid(Some(key)) else {
            return;
        };
        let view = H::hubs(f.cx);
        let p = f.painter.alpha(f.page_alpha);
        let cut = plx_ui::widgets::TOP_BAR_BOTTOM;
        let _clip = f.clip(p, Rect::new(0.0, cut, SCR_W, SCR_H - cut));
        if let Some(shelf) = self.grid.shelves.get(row) {
            shelf.redraw_focused(f, p, &self.cards_with(f.cx, view, row), self.section(row), Some(key));
        }
    }

    pub fn dev_focus_key<H: HomeLike>(
        &self,
        row: usize,
        col: usize,
        _cx: &Cx<'_, H>,
    ) -> Option<FocusKey<u32>> {
        Some(FocusKey {
            entry: self.entry,
            elem: self.rows.get(row)?.elem_at_col(col)?,
        })
    }
}

impl LogicalState for HomeScreen {
    fn write(&self, c: &mut Canon) {
        // Exhaustive field census. Entry/instance identity is encoded by Navigation; spinner
        // phase and backdrop resources only paint. Every motion value queried by input/reveal
        // is encoded below, including velocities that determine the next Tick's answer. A shelf
        // encodes its springs and focus (`Shelf::write`); the moves it has been told since its
        // last tick (`seen`, `left`) and its wake latch (`slept`, `dormant`) are hand-offs from an
        // event to the next `Tick`, not motion, and are not encoded (`dormant` is re-derived from
        // `snap` on every `Tick`).
        let Self { deck_press: _, caption_policy: _, entry: _, instance: _, groups: _, items: _, next_group: _, next_elem: _,
            // `elem_at` is derived from `rows`, which the census already covers via its elems.
            // `item_index` / `group_index` are caches of `items` / `groups`, which are covered.
            rows: _, elem_at: _, item_index: _, group_index: _, projected_generation: _, projected_extra: _, projection_epoch: _, cw_cards: _, cw_offset: _, carousel_anchor: _, rebound: _, ghost_cards: _, restored_scroll: _, restore_reveal: _, hold: _, since_prune: _, #[cfg(test)] cost: _, carousel: _,
            outgoing: _, hero_flip_cd: _, hero_slide: _, hero_dir: _, hero_auto: _, hero_pinned: _, covered: _,
            snap_target: _,
            // Whether the tick pulls the scroll to the focused shelf. What it decides is
            // `grid.scroll_target`, encoded below, and it is a hand-off from the pointer's events
            // (a wheel, a hover, a click) to the next `Tick`, like a shelf's `seen`.
            free: _,
            // A press hand-off from a click to its commit, like `free`: what it decides (whether
            // the commit opens the card) is an effect, and the page it moves is `snap_target`.
            reveal_press: _,
            visible_activation: _, cta_available: _, strip_chosen: _, snap: _, status_ms: _,
            hero_pop: _, tint: _, backdrop: _, grid: _,
            // The disc's membership is the Watchlist store's (the application feeds it); the flip
            // is paint, like Detail's.
            disc: _,
            // The plaintext question is the grant table's (`plex::grant::offers`), which no
            // recording can raise, and its alert only paints over a failed read-out. The clock
            // fact is `net::keypin`'s, likewise unraisable by a recording.
            plaintext: _, plaintext_alert: _, clock: _,
            // The hold hint is a paint-only standing note on a `Tick` timer: no input, reveal or
            // focus decision reads it, and it is not hashed (the way `status_ms` is not).
            hold_hint: _,
            // Wall-clock airing phase stamp of the Live TV row: invalidation tracker only.
            live_clock_stamp: _, preview_art: _, header_item: _, header_in_deck: _, play_return: _, preview_fade: _, exit_prompt: _, exit_return: _ } = self;
        c.f32(self.snap_target)
            .f32(self.snap.pos).f32(self.snap.vel)
            .f32(self.hero_flip_cd)
            .f32(self.hero_auto)
            .bool(self.covered)
            .option(self.visible_activation, |c, elem| {
                c.u32(elem);
            })
            .bool(self.cta_available)
            .bool(self.strip_chosen)
            .u32(self.next_group)
            .u32(self.next_elem)
            .seq(self.groups.len());
        for key in &self.groups {
            write_hub_identity(&key.identity, c);
            c.u32(key.group);
        }
        c.seq(self.items.len());
        for key in self.items.iter() {
            write_item_identity(&key.identity, c);
            c.u32(key.elem).u32(key.last_row).u32(key.last_col);
        }
        c.option(self.carousel.as_ref(), |c, (sid, rk)| {
            c.u32(u32::from(sid.raw())).str(rk);
        });
        c.option(self.outgoing.as_ref(), |c, (sid, rk)| {
            c.u32(u32::from(sid.raw())).str(rk);
        });
        c.f32(self.hero_slide.pos).f32(self.hero_slide.vel).f32(self.hero_dir);
        self.hero_pop.write_motion(c);
        c.option(self.projected_generation, |c, generation| { c.u32(generation); });
        c.f32(self.grid.scroll_y.pos).f32(self.grid.scroll_y.vel)
            .f32(self.grid.scroll_target).seq(self.rows.len());
        for (index, row) in self.rows.iter().enumerate() {
            write_hub_identity(&row.identity, c);
            c.u32(row.group.0).seq(row.elems.len());
            for elem in &row.elems { c.u32(*elem); }
            // a row with no shelf yet (the grid trails the rows by a sync) hashes as a resting one
            match self.grid.shelves.get(index) {
                Some(shelf) => shelf.write(c),
                None => Shelf::new(self.entry, RowStyle::HOME).write(c),
            }
        }
        c.seq(self.restored_scroll.len());
        for &(group, scroll) in &self.restored_scroll { c.u32(group).f32(scroll); }
        c.bool(self.restore_reveal);
    }

    fn probe(&self, out: &mut String) {
        out.push_str("home");
    }
}

impl<H: HomeLike> Focusable<H> for HomeScreen {
    fn groups(&self, cx: &Cx<'_, H>, out: &mut Vec<GroupSpec>) {
        if self.exit_prompt.groups(out, cx.measure) {
            return;
        }
        if self.plaintext_alert.groups(out) {
            return;
        }
        let view = H::hubs(cx);
        let hero_len = self.hero_len(view);
        let hero_rect = self
            .hero_button_rect(view, self.hero_last_slot(view), cx.measure)
            .unwrap_or(Rect::new(MARGIN_X, PLAY_Y, 0.0, HERO_CTRL_D));
        let band_row = self.band_row(cx.focus.current, 0);
        for (row, projection) in self.rows.iter().enumerate() {
            let top = GRID_TOP_Y + self.shelf_top(row, band_row, self.band_open_at(band_row)) - self.grid.scroll_target;
            let linked = self.linked(row).is_some();
            if linked {
                if let Some(rect) =
                    self.heading_rect(view, row, cx.measure, At::SpringTarget, cx.focus.current)
                {
                    out.push(linked_heading::group_spec(heading_group(projection.group), rect));
                }
            }
            out.push(GroupSpec {
                id: projection.group,
                kind: GroupKind::Row { wrap: false },
                // DOWN from the linked heading returns to the card this shelf remembered;
                // every other door keeps the shelf's nearest-column projection.
                seat: if linked {
                    linked_heading::shelf_seat(
                        &cx.focus,
                        heading_elem(projection.group),
                        projection.group,
                        Seat::Nearest,
                    )
                } else {
                    Seat::Nearest
                },
                reachable: AxisMask::BOTH,
                edge: [
                    EdgeRule::Geometric,
                    EdgeRule::Geometric,
                    EdgeRule::Stop,
                    EdgeRule::Stop,
                ],
                extent: Rect::new(
                    MARGIN_X,
                    top + CARD_DY,
                    SCR_W - 2.0 * MARGIN_X,
                    style_of(&projection.identity).h + plx_ui::caption_policy::band_h(&hub_policy(&projection.identity, self.caption_policy)),
                ),
                len: projection.row_len(),
                elem: ElemKind::Card,
            });
        }
        if hero_len > 0 {
            out.push(GroupSpec {
            id: HERO_GROUP,
            kind: GroupKind::Row { wrap: false },
            seat: Seat::First,
            // Play is reached only through declared links (Up from the first
            // row, Down from the strip): its extent in the header must never
            // win a geometric search from a lower shelf and skip a row. It
            // stands AFTER the shelves so a no-focus fallback seats the
            // first row (Continue Watching), where Home opens.
            reachable: AxisMask(0),
            edge: [
                EdgeRule::Geometric,
                EdgeRule::Geometric,
                EdgeRule::Screen,
                EdgeRule::Screen,
            ],
            extent: hero_rect,
            len: hero_len,
            elem: ElemKind::Control,
            });
        }
    }

    fn group_of(&self, key: &u32, cx: &Cx<'_, H>) -> Option<GroupId> {
        if let Some(answer) = self.exit_prompt.group_of(*key) {
            return answer;
        }
        if let Some(answer) = self.plaintext_alert.group_of(*key) {
            return answer;
        }
        match self.locate(*key)? {
            Located::Hero(slot) => self.hero_has(H::hubs(cx), slot).then_some(HERO_GROUP),
            Located::Item(row, _) | Located::SeeMore(row) => self.rows.get(row).map(|r| r.group),
            Located::Heading(row) => self.rows.get(row).map(|r| heading_group(r.group)),
        }
    }

    fn neighbour(&self, key: FocusKey<u32>, dir: Dir, cx: &Cx<'_, H>) -> Step<u32> {
        if let Some(step) = self.exit_prompt.neighbour(key, dir) {
            return step;
        }
        if let Some(step) = self.plaintext_alert.neighbour(key, dir) {
            return step;
        }
        let (slots, n) = self.hero_slots(H::hubs(cx));
        let next = match self.locate(key.elem) {
            Some(Located::Hero(slot)) => {
                // Left and Right walk the row in its drawn order, not in slot order.
                let at = slots[..n].iter().position(|&s| s == slot);
                match (dir, at) {
                    (Dir::Left, Some(at)) if at > 0 => Some(hero_elem(slots[at - 1])),
                    (Dir::Right, Some(at)) if at + 1 < n => Some(hero_elem(slots[at + 1])),
                    _ => None,
                }
            }
            Some(Located::Item(row, col)) => match dir {
                Dir::Left if col > 0 => self
                    .rows
                    .get(row)
                    .and_then(|r| r.elem_at_col(col - 1)),
                Dir::Right => self
                    .rows
                    .get(row)
                    .and_then(|r| r.elem_at_col(col + 1)),
                _ => None,
            },
            // The tile is the row's last stop: Left returns to its last card.
            Some(Located::SeeMore(row)) => match dir {
                Dir::Left => self.rows.get(row)
                    .and_then(|r| r.elems.len().checked_sub(1).and_then(|col| r.elem_at_col(col))),
                _ => None,
            },
            // One element, LEFT/RIGHT inert; UP/DOWN are the group's doors.
            Some(Located::Heading(_)) | None => None,
        };
        next.map(|elem| {
            Step::Move(FocusKey {
                entry: key.entry,
                elem,
            })
        })
        .unwrap_or(Step::Edge)
    }

    fn place(&self, key: &u32, cx: &Cx<'_, H>, at: At) -> Option<Placed> {
        if let Some(placed) = self.exit_prompt.place(*key, cx.measure) {
            return placed;
        }
        if let Some(placed) = self.plaintext_alert.place(*key) {
            return placed;
        }
        let view = H::hubs(cx);
        match self.locate(*key)? {
            Located::Hero(index) => {
                let mut base = self.hero_button_rect(view, index, cx.measure)?;
                if status_read(view).is_some() {
                    // StatusOverlay's lone action has no focus pop or press scale by design.
                    return Some(Placed { rect: base, rest_rect: base, clip: Rect::FULL,
                        index: Some(index as u32) });
                }
                if matches!(at, At::Drawn) {
                    base.x += self.slide_offsets().map_or(0.0, |(_, incoming)| incoming);
                }
                let scale = match at {
                    At::Drawn => self.hero_pop.scale_with(index, cx.press),
                    At::SpringTarget => {
                        if self.focused_loc(cx.focus.current) == Some(Located::Hero(index)) {
                            plx_ui::widgets::CTRL_FOCUS_SCALE
                        } else {
                            1.0
                        }
                    }
                };
                Some(Placed {
                    rect: base.scaled(scale),
                    rest_rect: base.scaled(plx_ui::widgets::CTRL_FOCUS_SCALE),
                    clip: Rect::FULL,
                    index: Some(index as u32),
                })
            }
            Located::Heading(row) => {
                let rect = self.heading_rect(view, row, cx.measure, at, cx.focus.current)?;
                Some(Placed {
                    rect,
                    rest_rect: rect,
                    clip: Rect::new(
                        0.0,
                        plx_ui::widgets::TOP_BAR_BOTTOM,
                        SCR_W,
                        SCR_H - plx_ui::widgets::TOP_BAR_BOTTOM,
                    ),
                    index: None,
                })
            }
            Located::Item(row, _) | Located::SeeMore(row) => {
                let shelf = self.grid.shelves.get(row)?;
                if matches!(at, At::Drawn) {
                    return shelf.place(cx, &self.cards_with(cx, view, row), key, self.section(row), At::Drawn);
                }
                // Where it will settle: the dive's destination, the settled layout. The
                // tile's column is the one after the last card.
                let col = match self.locate(*key) {
                    Some(Located::SeeMore(_)) => self.rows.get(row)?.elems.len(),
                    _ => self.item_col(row, *key)?,
                };
                let focus_row = self
                    .focused_grid(cx.focus.current)
                    .map(|(r, _)| r)
                    .unwrap_or(row);
                let y = GRID_TOP_Y + self.shelf_top(row, Some(focus_row), self.band_open_at(Some(focus_row))) - self.grid.scroll_target;
                let style = self.row_style(row);
                let base = Rect::new(
                    card_x(style, col, self.grid.scroll_x(row)),
                    y + CARD_DY,
                    style.w,
                    style.h,
                );
                let scale = if self.focused_grid(cx.focus.current) == Some((row, col)) {
                    style.focus_scale
                } else {
                    1.0
                };
                Some(Placed {
                    rect: base.scaled(scale),
                    rest_rect: base.scaled(style.focus_scale),
                    clip: self.section(row).clip,
                    index: Some(col as u32),
                })
            }
        }
    }

    fn reconcile(&self, want: FocusKey<u32>, cx: &Cx<'_, H>) -> FocusKey<u32> {
        if let Some(key) = self.exit_prompt.reconcile(want) {
            return key;
        }
        if let Some(key) = self.plaintext_alert.reconcile(want) {
            return key;
        }
        if let Some(located) = self.locate(want.elem) {
            let valid = match located {
                Located::Hero(slot) => self.hero_has(H::hubs(cx), slot),
                Located::Item(_, _) | Located::Heading(_) | Located::SeeMore(_) => true,
            };
            if valid {
                return want;
            }
            // Play's title left the catalog under a focus that was on it:
            // the first shelf card, unless Play itself still stands.
            if matches!(located, Located::Hero(_)) && self.hero_has(H::hubs(cx), 0) {
                return FocusKey { entry: want.entry, elem: HERO_PLAY_ELEM };
            }
        }
        if let Some(elem) = self.next_episode_of(want.elem) {
            return FocusKey { entry: want.entry, elem };
        }
        if let Some(saved) = self.items.iter().find(|k| k.elem == want.elem) {
            let hub_identity = match &saved.identity {
                HomeItemIdentity::Item { hub, .. } | HomeItemIdentity::Slot { hub, .. } => hub,
            };
            if let Some(row) = self.rows.iter().find(|r| &r.identity == hub_identity)
                .or_else(|| self.rows.get((saved.last_row as usize).min(self.rows.len().saturating_sub(1)))) {
                let col = (saved.last_col as usize).min(row.elems.len().saturating_sub(1));
                if let Some(&elem) = row.elems.get(col) {
                    return FocusKey {
                        entry: want.entry,
                        elem,
                    };
                }
            }
        }
        self.rows
            .iter()
            .find_map(|r| r.elems.first().copied())
            .map(|elem| FocusKey {
                entry: want.entry,
                elem,
            })
            .unwrap_or(FocusKey {
                entry: want.entry,
                elem: HERO_PLAY_ELEM,
            })
    }

    fn seat(&self, group: GroupId, from: Placed, _cx: &Cx<'_, H>) -> FocusKey<u32> {
        if let Some(key) = self.exit_prompt.seat(group, self.entry) {
            return key;
        }
        if let Some(key) = self.plaintext_alert.seat(group, self.entry) {
            return key;
        }
        if group == HERO_GROUP {
            return FocusKey {
                entry: self.entry,
                elem: HERO_PLAY_ELEM,
            };
        }
        if let Some(row) = self.rows.iter().find(|r| heading_group(r.group) == group) {
            return FocusKey {
                entry: self.entry,
                elem: heading_elem(row.group),
            };
        }
        let Some((row_index, row)) = self.rows.iter().enumerate().find(|(_, r)| r.group == group)
        else {
            return FocusKey {
                entry: self.entry,
                elem: HERO_PLAY_ELEM,
            };
        };
        // Down from Play lands back on the card focus left for it, not on
        // the column under the pill.
        if (from.rect.y - PLAY_Y).abs() < 1.0 {
            if let Some(elem) = self.play_return.filter(|elem| {
                matches!(self.locate(*elem), Some(Located::Item(r, _)) if r == row_index)
            }) {
                return FocusKey { entry: self.entry, elem };
            }
        }
        let col = ui_cards::column_near_x(
            from.rect.cx(),
            MARGIN_X,
            self.row_style(row_index).w + self.row_style(row_index).gap,
            self.row_style(row_index).w,
            self.grid.scroll_x(row_index),
            row.row_len(),
            from.index.unwrap_or(0) as usize,
        );
        FocusKey {
            entry: self.entry,
            elem: row.elem_at_col(col).unwrap_or(HERO_PLAY_ELEM),
        }
    }

    /// **The ids** (`home.<path>`): the hero `hero.play|info|watchlist` (the failure read-out's lone
    /// action is `hero.action`), each shelf `shelf.<row>.card.<n>`, the Continue Watching deck
    /// `continue.card.<n>`, a linked heading `shelf.<row>.heading`, and the plaintext question's
    /// answers, which are [`PlaintextAlert`]'s own (`alert.not_now|connect`: the alert names its
    /// answers, so the one question has one id set wherever it opens). `<row>` is the row's
    /// position in the page and `<n>` the card's place in the row's LISTING (the hub's window offset
    /// plus its place in the window, `CardSource::global`), so a window that pages never gives one id
    /// to another title; the card's `subject` (its ratingKey) is what a press names to stay safe
    /// when a publication moves them. A hero control's `subject` is the ratingKey of the hero item it acts
    /// on (the carousel advances by itself, so a press names the title it read); the failure read-out's
    /// `hero.action` has none. While the picture still shows the other side of the hero/grid door
    /// after a KEY crossed it, the focused element is not loaded, so a by-id press of it is refused as
    /// `unloaded` (its press would land on the element the picture shows, `activation_elem`) until the
    /// picture catches up (about 8 frames, 130 ms at 60 fps: the dive's midpoint). That projection
    /// still carries the element's own label and subject, but the state file lists neither for an
    /// element that is not loaded (`dispatch::snapshot`), so a reader of `state` sees `loaded: false`
    /// and no subject until the door has settled. A listing position the window does not hold is no
    /// element.
    fn a11y(&self, key: &u32, cx: &Cx<'_, H>) -> Option<A11y<'_>> {
        let own = self.element_a11y(key, cx)?;
        // A press on the engine's focused element lands where `activation_elem` says: while the picture
        // still shows the other side of the hero/grid door after a KEY crossed it, that is the element
        // the picture shows. A by-id press that names the focused element moves no focus
        // (`FocusEngine::set` answers `Nothing`), so it cannot clear the remap the way a scripted
        // arrival does (`[Down, press:X]`), and an element with no subject to compare (a linked
        // heading) cannot be refused by it either. So the focused element is NOT PRESSABLE while its
        // press would land elsewhere: `loaded: false`, which the dispatcher refuses as `unloaded`
        // for any press, named or bare, until the picture catches up (the retry is the caller's).
        // This projection keeps the element's own label and subject (it is still what the element
        // is), but the state file lists an element that is not loaded without text (`snapshot.rs`),
        // so a reader of `state` sees `loaded: false` and no subject, and asks again. `focus:` is
        // unaffected (only a press asks `loaded`). Any other element is pressed where it stands,
        // because a press moves focus to it first.
        let focused = cx.focus.current.is_some_and(|f| f.entry == self.entry && f.elem == *key);
        if focused && self.activation_elem(*key) != *key {
            return Some(own.with_loaded(false));
        }
        Some(own)
    }

    /// Every element of group `g` in index order: the hero's controls in ROW order, a shelf's cards
    /// (the window, placeholders included), a linked heading's one element, the alert's answers.
    fn a11y_elems(&self, g: GroupId, cx: &Cx<'_, H>, out: &mut Vec<u32>) {
        if self.exit_prompt.is_open() {
            EXIT_ANSWERS.elems(g, out);
            return;
        }
        if self.plaintext_alert.a11y_elems(g, out) {
            return;
        }
        if g == HERO_GROUP {
            let (slots, n) = self.hero_slots(H::hubs(cx));
            out.extend(slots[..n].iter().map(|&slot| hero_elem(slot)));
        } else if let Some(row) = self.rows.iter().find(|r| heading_group(r.group) == g && r.link.is_some()) {
            out.push(heading_elem(row.group));
        } else if let Some(row) = self.rows.iter().find(|r| r.group == g) {
            out.extend((0..row.row_len()).filter_map(|col| row.elem_at_col(col)));
        }
    }

    /// The inverse of [`Self::a11y`]: the path names its candidate (a hero slot, a row's card, a
    /// heading), and the projection of that candidate must answer the same path, so the two cannot
    /// disagree about what exists.
    fn a11y_find(&self, path: &A11yPath, cx: &Cx<'_, H>) -> Option<u32> {
        if self.exit_prompt.is_open() {
            return EXIT_ANSWERS.find(path);
        }
        if let Some(found) = self.plaintext_alert.a11y_find(path) {
            return found;
        }
        let mut segs = path.segs();
        let candidate = match (segs.next(), segs.next(), segs.next(), segs.next(), segs.next()) {
            (Some(Seg::Name("hero")), Some(Seg::Name(name)), None, ..) => match name {
                "play" | "action" => Some(hero_elem(0)),
                "info" => Some(hero_elem(1)),
                "watchlist" => Some(hero_elem(2)),
                _ => None,
            },
            (Some(Seg::Name("continue")), Some(Seg::Name("card")), Some(Seg::Index(n)), None, ..) => self
                .rows
                .iter()
                .position(|r| r.identity == HomeHubIdentity::ContinueWatching)
                .and_then(|row| self.card_in_listing::<H>(H::hubs(cx), row, n)),
            (Some(Seg::Name("shelf")), Some(Seg::Index(row)), Some(Seg::Name("card")), Some(Seg::Index(n)), None) => {
                self.card_in_listing::<H>(H::hubs(cx), row, n)
            }
            (Some(Seg::Name("shelf")), Some(Seg::Index(row)), Some(Seg::Name("heading")), None, ..) => {
                self.rows.get(row).map(|r| heading_elem(r.group))
            }
            (Some(Seg::Name("shelf")), Some(Seg::Index(row)), Some(Seg::Name("see_more")), None, ..) => {
                self.rows.get(row).map(|r| see_more_elem(r.group))
            }
            _ => None,
        }?;
        self.a11y(&candidate, cx).filter(|a| a.path == *path).map(|_| candidate)
    }
}

/// A row's id prefix: `continue` for the Continue Watching deck, else `shelf.<row>`.
fn shelf_path(projection: &HubProjection, row: usize) -> A11yPath {
    if projection.identity == HomeHubIdentity::ContinueWatching {
        A11yPath::new().name("continue")
    } else {
        A11yPath::new().name("shelf").index(row)
    }
}

/// What a host test outside this crate may read of the Continue Watching row: its elements in
/// column order, and whether its landing is still playing (an animation, or a ghost still fading).
#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, PartialEq, Eq)]
pub struct HomeProbe {
    pub cw_elems: Vec<u32>,
    pub animating: bool,
    /// The hero's bookmark disc: the title it was last fed a membership for, and the membership it
    /// wears (`Unknown` and `Off` draw the outline, `On` the filled face).
    pub disc: Option<([u8; 12], plx_data::catalog::Membership)>,
}

#[cfg(any(test, feature = "test-support"))]
impl HomeScreen {
    pub fn probe_for_test(&self) -> HomeProbe {
        let row = self.rows.iter().position(|r| r.identity == HomeHubIdentity::ContinueWatching);
        HomeProbe {
            cw_elems: row.map(|row| self.rows[row].elems.clone()).unwrap_or_default(),
            animating: row.is_some_and(|row| self.grid.shelves[row].landing_pending() || self.grid.shelves[row].has_ghosts()),
            disc: self.disc.of.map(|hex| (hex, self.disc.flip.membership())),
        }
    }
}

impl HomeScreen {
    /// The column of `elem` in row `row`.
    fn item_col(&self, row: usize, elem: u32) -> Option<usize> {
        self.elem_at.get(&elem).filter(|&&(r, _)| r as usize == row).map(|&(_, c)| c as usize)
    }

    /// Tell every row's shelf what moved (`FocusMoved`): it keeps no focus of its own and reads
    /// the engine's at the next tick. Presses and holds are NOT routed through it; they stay the
    /// page's own `activate` and `emit_item_menu`, on the element the engine holds.
    fn feed_shelves<H: HomeLike>(&mut self, ev: &ScreenEvent<H>, cx: &Cx<'_, H>, fx: &mut Effects<'_, H>) {
        let view = H::hubs(cx);
        let mut shelves = std::mem::take(&mut self.grid.shelves);
        for (row, shelf) in shelves.iter_mut().enumerate() {
            shelf.on(ev, cx, &self.cards_with(cx, view, row), fx);
        }
        self.grid.shelves = shelves;
    }

    /// Where the page stands: the billboard/shelves snap, the page's scroll and each shelf's scroll.
    fn place(&self) -> (f32, f32, Vec<f32>) {
        (self.snap.pos, self.grid.scroll_y.pos, self.grid.shelves.iter().map(ui_cards::Shelf::scroll).collect())
    }

    fn cancel_row_page<H: HomeLike>(&mut self, row: usize, cx: &Cx<'_, H>, fx: &mut Effects<'_, H>) {
        let requested = self.grid.shelves.get(row).is_some_and(ui_cards::Shelf::has_page_request);
        if let Some(shelf) = self.grid.shelves.get_mut(row) { shelf.drop_page_flight(); }
        if !requested { return; }
        if let Some(hub) = self.hub(H::hubs(cx), row).filter(|hub| hub.more || hub.offset > 0) {
            if let Some(cmd) = hub_page_cmd(&hub, |sid, id, key| HubsCmd::CancelPage { sid, id, key }) {
                fx.push(Fx::App(AppFx::Store(StoreId::Hubs, StoreCmd::Hubs(cmd))));
            }
        }
    }

    fn activation_elem(&self, engine_elem: u32) -> u32 {
        let engine_grid = self.locate(engine_elem).is_some_and(|loc| self.on_grid_page(loc));
        let picture_grid = self.snap.pos >= 0.5;
        if engine_grid != picture_grid {
            self.visible_activation.unwrap_or(engine_elem)
        } else {
            engine_elem
        }
    }

    /// An element's own projection, whatever the picture shows ([`Focusable::a11y`] is this one, but
    /// not loaded while the press on the engine's focused element would land on another).
    fn element_a11y<H: HomeLike>(&self, key: &u32, cx: &Cx<'_, H>) -> Option<A11y<'_>> {
        // while the question is open its answers are the page's only elements
        if self.exit_prompt.is_open() {
            return EXIT_ANSWERS.a11y(*key);
        }
        if let Some(answer) = self.plaintext_alert.a11y(*key) {
            return answer;
        }
        let view = H::hubs(cx);
        match self.locate(*key)? {
            Located::Hero(slot) => {
                if !self.hero_has(view, slot) {
                    return None;
                }
                let name = match slot {
                    _ if status_read(view).is_some() => "action",
                    0 => "play",
                    1 => "info",
                    _ => "watchlist",
                };
                let a = A11y::new(A11yPath::new().name("hero").name(name), A11yRole::Button);
                // The ratingKey of the hero item the controls act on NOW (`selected_hero`, the one every
                // activation reads), because the carousel advances by itself: a bare `press home.hero.play`
                // plays whatever title is showing at that frame. The failure read-out's lone action acts
                // on no title, and an item with no key has no subject to name.
                Some(match self.header_item_for(view, self.focused_loc(cx.focus.current))
                    .map(|item| item.rk.as_str()).filter(|rk| !rk.is_empty() && name != "action") {
                    Some(rk) => a.with_subject(rk.to_owned()),
                    None => a,
                })
            }
            Located::Heading(row) => {
                let title = self.rows.get(row)?.title.as_str();
                Some(A11y::new(shelf_path(self.rows.get(row)?, row).name("heading"), A11yRole::Button).with_label(title))
            }
            Located::Item(row, col) => {
                let projection = self.rows.get(row)?;
                // a slot whose card has not landed exists and can be focused, not pressed: it is
                // not loaded, which `card_a11y` says by the same rule the shelf's draw skips it by
                Some(ui_cards::card_a11y::<H, _>(shelf_path(projection, row), &self.cards_with(cx, view, row), col))
            }
            Located::SeeMore(row) => {
                let projection = self.rows.get(row)?;
                Some(A11y::new(shelf_path(projection, row).name("see_more"), A11yRole::Button)
                    .with_label(SEE_MORE_LABEL))
            }
        }
    }

    /// The hero controls in row order, as slots, and how many: the failure read-out's lone action,
    /// else Play, the bookmark disc when the selected title has one, then Info.
    fn hero_slots(&self, view: HubsView<'_>) -> ([usize; HERO_NBTN], usize) {
        match status_read(view) {
            Some((_, _, action)) => ([0, 0, 0], usize::from(action.is_some())),
            // The header's lone Play button, when the standing title can
            // play. No Info/disc seats. OK on a poster still opens its
            // detail (or plays, Continue Watching per the deck setting).
            None => ([0, 1, 0], usize::from(self.play_item(view).is_some())),
        }
    }

    fn hero_len(&self, view: HubsView<'_>) -> usize {
        self.hero_slots(view).1
    }

    fn hero_has(&self, view: HubsView<'_>, slot: usize) -> bool {
        let (slots, n) = self.hero_slots(view);
        slots[..n].contains(&slot)
    }

    /// The slot at the row's end (the group's focus extent).
    fn hero_last_slot(&self, view: HubsView<'_>) -> usize {
        let (slots, n) = self.hero_slots(view);
        slots[n.saturating_sub(1)]
    }

    /// The title the hero shows now, for the application's Watchlist feed. `None` while the
    /// failure read-out or a title with no Watchlist identity is up.
    pub fn watchlist_hex(&self) -> Option<[u8; 12]> {
        self.disc.shown
    }

    /// The application's answer: `hex`'s membership on the Watchlist (`Unknown` while the list is
    /// unread, which wears the Add face). See [`plx_appkit::watchlist_disc::Disc::set`] for when this flips and when it snaps.
    pub fn set_watchlist(&mut self, hex: [u8; 12], membership: plx_data::catalog::Membership) {
        self.disc.set(hex, membership);
    }

    fn hero_button_rect(
        &self,
        view: HubsView<'_>,
        index: usize,
        measure: &dyn Measure,
    ) -> Option<Rect> {
        if let Some((_, _, action)) = status_read(view) {
            if index != 0 || action.is_none() {
                return None;
            }
            return status_overlay(view, &self.plaintext, &self.clock)?.action_frame_measured(measure);
        }
        if index != 0 {
            return None;
        }
        let item = self.play_item(view)?;
        let (label, progress) = hero_action(item);
        Some(play_rect(measure, &label, progress.is_some()))
    }
}

impl<H: HomeLike> Machine<H> for HomeScreen {
    type Ev = ScreenEvent<H>;

    fn step(&mut self, ev: &Self::Ev, cx: &Cx<'_, H>, fx: &mut Effects<'_, H>) -> Handled {
        // What the page draws under each poster is the Under posters setting, and what its Continue
        // Watching deck's tile promises is the Continue Watching setting. Settings changes both
        // while it covers Home and nothing else tells the page about it: this is where they are
        // noticed, on whichever event comes first, and it is what repaints the page (a returning
        // Home raises no damage of its own, see `Uncover`).
        let inputs = H::screen_inputs(cx);
        let pressed = crate::registry::moved(&mut self.deck_press, inputs.preference::<plx_plex::plex::session::DeckPressPref>());
        if crate::registry::moved(&mut self.caption_policy, crate::registry::captions::policy_for(inputs)) | pressed {
            fx.invalidate(Provenance::Nav);
        }
        match self.exit_prompt.step(ev, cx) {
            PromptStep::Pass => {}
            PromptStep::Done(handled) => return handled,
            PromptStep::Answer(true) => {
                fx.push(Fx::App(AppFx::Loop(LoopReq::ExitApp)));
                return Handled::Yes;
            }
            PromptStep::Answer(false) => {
                if let Some(elem) = self.exit_return.take() {
                    self.reseat(
                        FocusTarget::Elem(FocusKey { entry: self.entry, elem }),
                        cx,
                        fx,
                    );
                }
                fx.invalidate(Provenance::Input);
                return Handled::Yes;
            }
        }
        match self.plaintext_alert.step(ev, cx) {
            AlertStep::Pass => {}
            AlertStep::Done(handled) => return handled,
            AlertStep::Answer(cmd) => {
                if let Some(cmd) = cmd {
                    fx.push(Fx::App(AppFx::Session(cmd)));
                }
                let target = self.rows.first().map_or(
                    FocusTarget::ContainerGroup(HERO_GROUP),
                    |row| FocusTarget::ContainerGroup(row.group),
                );
                self.reseat(target, cx, fx);
                fx.invalidate(Provenance::Input);
                return Handled::Yes;
            }
        }
        if let ScreenEvent::Input(InputEvent { at, kind: InputKind::Key { key, edge, .. }, .. }) = ev {
            self.backdrop.note_key(*key, *edge, at.ms);
        }
        if let ScreenEvent::Input(InputEvent { kind: InputKind::Key { .. }, .. }) = ev {
            self.reveal_press = None;
        }
        // A click brings the page to what it clicked, the way a key's move does; a click on a
        // card the screen shows only part of does only that (`reveal_press`).
        if let ScreenEvent::Input(InputEvent { kind: InputKind::Click { hit: Some(elem), .. }, .. }) = ev {
            if let Some(loc) = self.locate(*elem) {
                self.reveal_press = matches!(loc, Located::Item(..) | Located::SeeMore(_))
                    .then(|| Focusable::<H>::place(self, elem, cx, At::Drawn))
                    .flatten()
                    .filter(|placed| placed.rect.y < 0.0 || placed.rect.y + placed.rect.h > SCR_H)
                    .map(|_| *elem);
                self.free = false;
                if loc.on_grid() {
                    self.snap_target = 1.0;
                }
                if let Located::Item(row, _) | Located::SeeMore(row) = loc {
                    if let Some(shelf) = self.grid.shelves.get_mut(row) { shelf.unfree(); }
                }
                fx.invalidate(Provenance::Input);
            }
        }
        match ev {
            // The pointer's sideways glide moves the shelf under it, which stays where it put it
            // until a key moves along it or a click lands on one of its cards (`Shelf::glide`).
            ScreenEvent::Input(InputEvent { kind: InputKind::Pan { dx, y, .. }, .. }) => {
                if dx.is_finite() {
                    let under = (0..self.grid.shelves.len()).find(|&row| {
                        let top = self.grid.base_y(row);
                        self.shelf_on_screen(row) && *y >= top && *y < top + CARD_DY + self.row_style(row).h + self.grid.under_band(row)
                    });
                    if let (Some(row), Some(n)) = (under, under.and_then(|row| self.rows.get(row)).map(|hub| hub.row_len())) {
                        if let Some(shelf) = self.grid.shelves.get_mut(row) {
                            shelf.glide(*dx, n);
                            fx.invalidate(Provenance::Input);
                        }
                    }
                }
                Handled::Yes
            }
            // A wheel (the pointer's edge glide, a fractional one every frame) moves the page
            // itself, focus staying where it is, through the shelves by `ROW_PITCH` a row.
            // There is no hero page above the first shelf to wheel back to.
            ScreenEvent::Input(InputEvent { kind: InputKind::Wheel { dy }, .. }) => {
                if !dy.is_finite() || self.rows.is_empty() {
                    return Handled::Yes;
                }
                self.free = true;
                let max = self.max_scroll();
                let min = self.rest_scroll_of(0);
                let to = self.grid.scroll_target - dy * ROW_PITCH;
                self.grid.scroll_target = to.clamp(min, max.max(self.grid.scroll_target));
                fx.invalidate(Provenance::Input);
                Handled::Yes
            }
            ScreenEvent::Mount => {
                self.sync_catalog(cx);
                Handled::Yes
            }
            ScreenEvent::RestoreMemory(PageMemory::Home(memory)) => {
                // The dispatcher hands this to the host page of EVERY dismissal, and a covered page
                // comes back to the place and projection it was frozen at: that is not a change.
                // A body minted again (a pop, an eviction) lands somewhere else, and is.
                let before = (self.projected_tuple(), self.place());
                self.adopt_shows(memory, H::hubs(cx));
                self.restore(memory);
                self.sync_catalog(cx);
                self.cta_available = !self.rows.is_empty() || self.hero_len(H::hubs(cx)) > 0;
                if before != (self.projected_tuple(), self.place()) {
                    fx.invalidate(Provenance::Nav);
                }
                Handled::Yes
            }
            ScreenEvent::Enter(enter) => {
                // A page that ARRIVES (a push, a root, a tab) is drawn for the first time and
                // paints; one that RETURNS (`Restored`: a modal's dismissal, a pop) is the page it
                // was, and paints again only if what it draws changed while it was away.
                let changed = self.sync_catalog_changed(cx);
                if changed || matches!(enter, Enter::Fresh { .. }) {
                    fx.invalidate(Provenance::Nav);
                }
                Handled::Yes
            }
            ScreenEvent::Cover => {
                for row in 0..self.rows.len() { self.cancel_row_page(row, cx, fx); }
                self.covered = true;
                Handled::Yes
            }
            ScreenEvent::Uncover => {
                self.covered = false;
                self.restart_hero_countdown();
                // **Damage only for what changed under the cover.** Raised unconditionally this
                // made Home redraw itself on the BACK commit of every glass menu: the page damage
                // retakes the host snapshot on the close's first frame, which is the frame that
                // redraws the page into it, re-sources the tab bar's blur and re-latches the dim
                // (131% of a 60 Hz frame's GPU budget on the TV). What a covered Home can have
                // missed is the catalog (reported here) and the Under posters setting (reported by
                // `step`'s head, which raises its own damage); `covered` and the hero countdown
                // are not drawn.
                if self.sync_catalog_changed(cx) {
                    fx.invalidate(Provenance::Nav);
                }
                Handled::Yes
            }
            ScreenEvent::Tick(tick) => {
                self.tick(*tick, cx, fx);
                Handled::Yes
            }
            ScreenEvent::StoreChanged(ord, _) if *ord == StoreId::Browse.ord() => {
                if self.sync_catalog_changed(cx) {
                    if self.rows.is_empty() {
                        self.snap_target = 0.0;
                    }
                    fx.invalidate(Provenance::Landing(fx.from()));
                }
                Handled::Yes
            }
            ScreenEvent::StoreChanged(ord, _)
                if *ord == StoreId::Hubs.ord() || *ord == StoreId::LiveTv.ord() =>
            {
                if *ord == StoreId::Hubs.ord() {
                    for shelf in &mut self.grid.shelves { shelf.reset_page_requests(); }
                }
                self.projected_generation = None;
                self.projected_extra = None;
                self.sync_catalog(cx);
                if self.rows.is_empty() {
                    self.snap_target = 0.0;
                }
                fx.invalidate(Provenance::Landing(fx.from()));
                Handled::Yes
            }
            ScreenEvent::FocusMoved { from, to, by } => {
                if let Some((row, _)) = self.focused_grid(*from) {
                    if self.focused_grid(Some(*to)).is_none_or(|(next, _)| next != row) {
                        self.cancel_row_page(row, cx, fx);
                    } else if let Some(shelf) = self.grid.shelves.get_mut(row) {
                        // A page the store gave up on leaves no landing to clear the latch.
                        shelf.reset_page_requests();
                    }
                }
                self.feed_shelves(ev, cx, fx);
                let from_loc = from.and_then(|key| self.locate(key.elem));
                let to_loc = self.locate(to.elem);
                // The header stands on the card focus rests on, and Down from
                // Play returns to it: captured on the move itself, so Up to
                // Play a beat after landing on a poster never swaps the
                // header (or Play's title) back to the previous one.
                if let Some(item) = self.preview_focus(H::hubs(cx), to_loc) {
                    self.header_item = Some((item.sid, item.rk.clone()));
                    if let Some(Located::Item(row, _)) = to_loc {
                        self.header_in_deck = self.rows.get(row)
                            .is_some_and(|r| r.identity == HomeHubIdentity::ContinueWatching);
                    }
                    self.play_return = Some(to.elem);
                }
                if *by == By::Script {
                    // A scripted arrival (a by-id `focus:`/`press:`) NAMES what the press that
                    // follows acts on, and the dispatcher queues that press in the same frame, before
                    // the dive has run a tick. The picture's remap is for a hand on the remote that
                    // has not yet seen the page move, so it never applies here, and one a key left
                    // behind does not survive the move either. The dive itself still runs: the
                    // remap is where a press lands, not the picture.
                    self.visible_activation = None;
                } else if let (Some(a), Some(b)) = (from_loc, to_loc) {
                    if self.on_grid_page(a) != self.on_grid_page(b) {
                        self.visible_activation = from.map(|key| key.elem);
                    }
                }
                // A hover moves focus, never the page: the pointer scrolls by the screen's edges
                // (and a click by what it clicked). Every other move brings the page to the focus.
                if *by == By::Pointer {
                    self.free = true;
                } else {
                    self.free = false;
                    match to_loc {
                        Some(Located::Item(_, _) | Located::Heading(_) | Located::SeeMore(_)) => self.snap_target = 1.0,
                        _ => {}
                    }
                }
                // The jump to a saved region is what a restore can change that the page draws, beyond
                // the focus itself. A covered page comes back to the place it was frozen at (the
                // dispatcher hands every dismissal's host its `RestoreMemory`), so the jump is
                // usually a no-op: read where the page stands before and after it.
                let jumped = matches!(by, By::Restore) && self.restore_reveal;
                let placed = jumped.then(|| self.place());
                if jumped {
                    // A restored page opens at its saved region, rather than replaying the
                    // hero-to-grid door with an invisible engine cursor during the transition.
                    self.restore_reveal = false;
                    self.snap.jump(self.snap_target);
                    self.visible_activation = None;
                    let reveal = match to_loc {
                        Some(Located::Item(row, col)) => Some((row, col)),
                        Some(Located::SeeMore(row)) =>
                            self.rows.get(row).map(|hub| (row, hub.elems.len())),
                        _ => None,
                    };
                    if let Some((row, col)) = reveal {
                        // The saved viewport is a preference, not an assertion about today's
                        // catalog order. Rest the reconciled item's shelf before first draw.
                        if let (Some(shelf), Some(hub)) =
                            (self.grid.shelves.get_mut(row), self.rows.get(row))
                        {
                            let count = hub.row_len();
                            let scroll = ui_cards::scroll_into_view(shelf.scroll(), col, count,
                                style_of(&hub.identity).w, style_of(&hub.identity).gap, SCR_W - 2.0 * MARGIN_X);
                            shelf.restore_scroll(scroll, count);
                        }
                        self.grid.scroll_target = self.rest_scroll_of(row);
                        self.grid.scroll_y.jump(self.grid.scroll_target);
                    }
                    self.layout_grid();
                }
                if to.elem >= plx_ui::dispatch::STRIP_BASE && matches!(by, By::Dir | By::Pointer | By::Script)
                {
                    self.strip_chosen = true;
                } else if to_loc.is_some() {
                    self.strip_chosen = false;
                }
                if matches!(by, By::Dir | By::Pointer | By::Script) {
                    self.restart_hero_countdown();
                }
                // **A focus that did not move repaints nothing.** A modal's dismissal re-enters the
                // covered page, and `FocusEngine::enter` announces the key it already holds as
                // `from == to` (the page learns of its own reveal, and was drawn with that focus).
                // Page damage retakes a frozen host's snapshot on the close's first frame, which is
                // the cost the account menu's BACK paid with the chip focused.
                if from.as_ref() != Some(to) || placed.is_some_and(|before| before != self.place()) {
                    fx.invalidate(Provenance::Input);
                }
                Handled::Yes
            }
            ScreenEvent::PressCommit(_) => {
                if let Some(elem) = cx
                    .focus
                    .current
                    .filter(|k| k.entry == self.entry)
                    .map(|k| k.elem)
                {
                    // the click that brought a partly shown card into view does not open it
                    if self.reveal_press.take() != Some(elem) {
                        self.activate(elem, cx, fx);
                    }
                }
                Handled::Yes
            }
            ScreenEvent::Activate(elem) => {
                self.activate(*elem, cx, fx);
                Handled::Yes
            }
            ScreenEvent::PressHold(_) => self.emit_item_menu(cx, fx),
            ScreenEvent::App(AppMsg::Home(command)) => {
                self.sync_catalog(cx);
                self.command(*command, cx, fx)
            }
            ScreenEvent::Input(InputEvent {
                kind:
                    InputKind::Key {
                        key,
                        edge: Edge::Down | Edge::Repeat,
                        at_edge,
                        ..
                    },
                ..
            }) if *at_edge && matches!(key, Key::Left | Key::Right) => {
                let direction = if *key == Key::Left { -1 } else { 1 };
                if let Some((row, _)) = self.focused_grid(cx.focus.current) {
                    if let Some(shelf) = self.grid.shelves.get_mut(row) { shelf.reset_page_requests(); }
                }
                if matches!(self.focused_loc(cx.focus.current), Some(Located::Hero(_)))
                    && self.step_deck(H::hubs(cx), direction)
                {
                    fx.invalidate(Provenance::Input);
                    Handled::Yes
                } else {
                    Handled::No
                }
            }
            ScreenEvent::Input(InputEvent {
                kind:
                    InputKind::Key {
                        key,
                        wcode,
                        edge: Edge::Down,
                        ..
                    },
                ..
            }) if *key == Key::Back || (*key == Key::Other && *wcode == WCODE_EXIT) => {
                // Back at Home's root (and EXIT) asks before leaving:
                // "Thoát ứng dụng?" Hủy / Thoát, seated on Hủy.
                self.exit_return = cx.focus.current
                    .filter(|k| k.entry == self.entry)
                    .map(|k| k.elem);
                self.exit_prompt.open_paragraphs(c"Thoát ứng dụng?", Vec::new());
                self.reseat(FocusTarget::ContainerGroup(EXIT_GROUP), cx, fx);
                fx.invalidate(Provenance::Input);
                Handled::Yes
            }
            _ => Handled::No,
        }
    }
}

impl<H: HomeLike> Screen<H> for HomeScreen {
    /// A grid card only: the hero and a heading are not a card, so an opener has no rect for them.
    fn focused_card<'a>(&self, cx: &Cx<'a, H>, focus: Option<plx_machine::machine::FocusKey<u32>>, at: Option<At>) -> Option<plx_ui::screen::FocusedCard<'a>> {
        let key = focus.filter(|k| k.entry == self.entry)?;
        self.focused_grid(Some(key))?;
        let item = self.focused_item(Some(key), cx)?;
        let placed = at.and_then(|at| Focusable::<H>::place(self, &key.elem, cx, at));
        Some(plx_ui::screen::FocusedCard::new(item, placed))
    }
    fn focused_card_rect(&self, cx: &Cx<'_, H>, focus: Option<plx_machine::machine::FocusKey<u32>>, at: At) -> Option<Rect> {
        HomeScreen::focused_rect::<H>(self, focus, cx, at)
    }
    fn redraw_focused(&self, f: &mut DrawFrame<'_, '_, H>, focus: Option<plx_machine::machine::FocusKey<u32>>) {
        HomeScreen::redraw_focused::<H>(self, f, focus)
    }
    fn glides(&self) -> bool { true }
    fn held_step_ms(&self) -> Option<u32> { Some(crate::registry::CARD_REPEAT_MS) }
    fn name(&self) -> &'static str {
        super::registry::word::HOME
    }
    fn state(&self) -> &dyn LogicalState {
        self
    }
    fn crumb(&self, _cx: &Cx<'_, H>) -> Option<Cow<'_, str>> {
        None
    }
    fn prepare(&mut self, _budget: &mut Budget, _cx: &Cx<'_, H>) {}
    fn draw(&mut self, f: &mut DrawFrame<'_, '_, H>) {
        self.draw_page(f);
    }
    fn render(&self) -> RenderStrategy {
        RenderStrategy::Page
    }
    fn strip_reachable(&self) -> bool {
        // Up from the first row reaches the strip; there is no hero row between.
        true
    }
    fn links(&self, out: &mut Vec<Link>) {
        // **Every vertical door is declared.** The strip and Play stand in
        // the header, geometrically nearer a deep row than the shelf above
        // it (which rests a pitch off the top): left to the geometric
        // search, Up from Phim Việt Nam skipped Continue Watching for the
        // strip (owner video, 2026-12-15). Links win over geometry, so
        // the chain is spelled out: strip <-> Play <-> first row <-> each
        // next row, with a linked heading between its shelf and the one
        // above. First match wins, so Play's Down door (to the row it
        // returns to) precedes a linked first heading's.
        // Down from the strip lands on Play only while it stands (focus
        // last rested in Continue Watching, or nowhere yet); otherwise
        // straight to the first row, since no Play stands below it.
        let play_stands = self.header_item.is_none() || self.header_in_deck;
        out.push(Link {
            from: plx_ui::containers::tabs::STRIP,
            dir: Dir::Down,
            to: if play_stands { HERO_GROUP }
                else { self.rows.first().map_or(HERO_GROUP, |r| r.group) },
        });
        out.push(Link {
            from: HERO_GROUP,
            dir: Dir::Up,
            to: plx_ui::containers::tabs::STRIP,
        });
        if let Some(row) = self.play_return_row().and_then(|row| self.rows.get(row)) {
            out.push(Link { from: HERO_GROUP, dir: Dir::Down, to: row.group });
        }
        for (row, projection) in self.rows.iter().enumerate() {
            let above = if row == 0 {
                HERO_GROUP
            } else {
                self.rows[row - 1].group
            };
            if projection.link.is_some() {
                let heading = heading_group(projection.group);
                out.extend(linked_heading::links(heading, projection.group));
                out.push(Link { from: heading, dir: Dir::Up, to: above });
                out.push(Link { from: above, dir: Dir::Down, to: heading });
            } else {
                out.push(Link { from: projection.group, dir: Dir::Up, to: above });
                if row > 0 {
                    out.push(Link {
                        from: self.rows[row - 1].group,
                        dir: Dir::Down,
                        to: projection.group,
                    });
                }
            }
        }
    }
    fn memory(&self) -> H::Memory {
        PageMemory::Home(HomeMemory {
            groups: self.groups.clone(),
            items: Arc::clone(&self.items),
            next_group: self.next_group,
            next_elem: self.next_elem,
            carousel: self.carousel.clone(),
            strip_chosen: self.strip_chosen,
            scroll_y: self.grid.scroll_y.pos,
            row_scroll: self.rows.iter().enumerate()
                .map(|(index, row)| (row.group.0, self.grid.scroll_x(index)))
                .chain(self.restored_scroll.iter().copied()).collect(),
            // Column order: a hash map's order would make two memories of one page differ.
            cw_shows: self.rows.iter().find(|r| r.identity == HomeHubIdentity::ContinueWatching)
                .map_or_else(Vec::new, |row| row.elems.iter()
                    .filter_map(|&elem| {
                        let card = self.cw_cards.get(&elem)?;
                        Some((elem, card.sid, card.rk.clone(), show_of(card)?.to_owned()))
                    })
                    .collect()),
            cw_offset: self.cw_offset,
        })
    }
    fn memory_at(&self, _focus: Option<FocusKey<u32>>) -> H::Memory {
        <HomeScreen as Screen<H>>::memory(self)
    }
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
    fn as_any_mut(&mut self) -> Option<&mut dyn std::any::Any> {
        Some(self)
    }
}

fn write_hub_identity(identity: &HomeHubIdentity, c: &mut Canon) {
    match identity {
        HomeHubIdentity::ContinueWatching => {
            c.u32(0);
        }
        HomeHubIdentity::Identifier { sid, id, key } => {
            c.u32(1).u32(u32::from(sid.raw())).str(id).str(key);
        }
        HomeHubIdentity::Key { sid, key } => {
            c.u32(2).u32(u32::from(sid.raw())).str(key);
        }
        HomeHubIdentity::Ephemeral {
            generation,
            ordinal,
        } => {
            c.u32(3).u32(*generation).u32(*ordinal);
        }
    }
}

fn write_item_identity(identity: &HomeItemIdentity, c: &mut Canon) {
    match identity {
        HomeItemIdentity::Item { hub, sid, rk } => {
            c.u32(0);
            write_hub_identity(hub, c);
            c.u32(u32::from(sid.raw())).str(rk);
        }
        HomeItemIdentity::Slot {
            hub,
            generation,
            ordinal,
        } => {
            c.u32(1);
            write_hub_identity(hub, c);
            c.u32(*generation).u32(*ordinal);
        }
    }
}

fn pinned_snap(target: f32, rows: usize) -> f32 {
    if rows == 0 {
        0.0
    } else {
        target
    }
}

fn status_read(
    view: HubsView<'_>,
) -> Option<(
    &'static std::ffi::CStr,
    StatusKind,
    Option<&'static std::ffi::CStr>,
)> {
    if view.hub_count() > 0 {
        return None;
    }
    Some(match view.state {
        plx_data::pms::HubState::Loading => {
            // placeholder-exempt: builds the value only; counted where drawn (StatusOverlay::draw_geometry, Working)
            (plx_os::i18n::msg::browse_home_loading_c(), StatusKind::Working, None)
        }
        plx_data::pms::HubState::Failed => (
            plx_os::i18n::msg::browse_home_failed_c(),
            StatusKind::Failed,
            Some(plx_os::i18n::msg::browse_action_retry_c()),
        ),
        plx_data::pms::HubState::Ready => (
            plx_os::i18n::msg::browse_home_empty_c(),
            StatusKind::Empty,
            Some(plx_os::i18n::msg::browse_home_refresh_c()),
        ),
    })
}

/// **The hub read-out, built ONCE for its draw and its hit rect** — the same kind, caption and
/// action on both, so the pill a click lands in is the pill on screen. It fills the page, so a
/// failure stands on the shared page lines (`StatusOverlay::page`), level with the sign-in
/// failure's and a Library section's; loading and the empty answer stay centred.
///
/// A failure while discovery offers "Connect without encryption?" for a server (`plaintext`)
/// says why in the reason slot and — until it is answered — makes *Connect* the primary
/// (`screens::plaintext_question`, shared with the sign-in and a Library source's read-out).
fn status_overlay<'a>(view: HubsView<'_>, plaintext: &'a OfferWatch, clock: &ClockWatch) -> Option<StatusOverlay<'a>> {
    let (caption, kind, action) = status_read(view)?;
    // Home's hub failure carries no typed cause of its own — it is the same untyped "can't reach
    // the server" verdict as the Library's own, so the two share the glyph rather than one
    // inventing a cause the other doesn't have.
    let mut overlay = StatusOverlay::new(Rect::FULL, caption, kind).page(plx_ui::icons::Icon::ServerBadgeMinus);
    let mut action = action;
    if kind == StatusKind::Failed {
        if let (Some(verdict), Some(reason)) = (plaintext.verdict(), plaintext.reason()) {
            overlay = overlay.reason(reason);
            action = Some(plaintext_question::primary(Some(verdict)));
        } else if let Some((reason, glyph)) = clock.reason() {
            // No offer to answer: a wrong clock is the one cause the read-out can name, and it
            // brings its own glyph (the same placement, a different mark).
            overlay = overlay.reason(reason).page(glyph);
        }
    }
    Some(match action {
        Some(label) => overlay.action(label),
        None => overlay,
    })
}


/// The focus element of hero control `slot`.
fn hero_elem(slot: usize) -> u32 {
    match slot {
        0 => HERO_PLAY_ELEM,
        1 => HERO_INFO_ELEM,
        _ => HERO_WATCHLIST_ELEM,
    }
}

/// The catalog id the hero's bookmark disc acts on: the item's own, or its show's for a season or
/// an episode. `None` (no `plex://movie|show` guid, or a collection) means no disc at all, which is
/// what Detail does too; Home does not resolve a missing id through the server record as the item
/// menu does, because the disc's presence moves the focus row and must not appear a beat late.
#[cfg(test)]
fn disc_hex(item: &PmsMovie) -> Option<[u8; 12]> {
    item.watchlist_subject().and_then(|(_, hex, _)| hex)
}

/// The bookmark disc's Home half: which title the shared [`plx_appkit::watchlist_disc::Disc`] is
/// for, and the title that was shown before it (the page sliding out keeps its face). The hero
/// rotates through many titles on the one disc; everything about the flip itself is the `Disc`'s.
/// Fed by the application.
#[derive(Default)]
struct HeroDisc {
    /// The title the application last fed a membership for.
    of: Option<[u8; 12]>,
    /// That title's membership and flip, stepped toward its face.
    flip: plx_appkit::watchlist_disc::Disc,
    /// The previous title and whether it wore the filled face, for the page sliding out.
    prev: Option<([u8; 12], bool)>,
    /// The title the hero shows now, cached each tick for the application's feed.
    shown: Option<[u8; 12]>,
}

impl HeroDisc {
    /// What a press on the disc of `item` asks for, `None` when it names no title.
    fn press(&mut self, item: &PmsMovie) -> Option<crate::registry::ItemMenuAction> {
        use crate::registry::ItemMenuAction as Action;
        let (kind, hex, _) = item.watchlist_subject()?;
        let hex = hex?;
        let on = self.of == Some(hex) && self.flip.membership() == plx_data::catalog::Membership::On;
        self.flip.press();
        Some(if on {
            Action::WatchlistRemove(plx_data::watchlist::guid_of(kind, &hex))
        } else {
            Action::WatchlistAdd { hex }
        })
    }

    /// The membership of `hex`. A different title (the hero rotated) rests the disc on its face and
    /// keeps the title that left as `prev`; the same title is the `Disc`'s own rule
    /// ([`plx_appkit::watchlist_disc::Disc::set`]), so the flip plays only on a real membership
    /// change of the shown title.
    fn set(&mut self, hex: [u8; 12], m: plx_data::catalog::Membership) {
        if self.of == Some(hex) {
            self.flip.set(m);
        } else {
            self.prev = self.of.map(|h| (h, plx_appkit::watchlist_disc::target(self.flip.membership()) >= 1.0));
            self.flip.reset(m);
            self.of = Some(hex);
        }
    }

    /// The flip progress the page of the title `hex` draws its disc at.
    #[cfg(test)]
    fn progress(&self, hex: [u8; 12]) -> f32 {
        match (self.of, self.prev) {
            (Some(h), _) if h == hex => self.flip.pos(),
            (_, Some((h, filled))) if h == hex => f32::from(filled),
            _ => 0.0,
        }
    }

    /// Step the flip toward the face of the title it belongs to.
    fn step(&mut self, dt: f32) {
        if self.of.is_some() {
            self.flip.step(dt);
        }
    }
}

/// Where each hero control sits for one hero item (shared by the draw, the hit rects and the focus
/// extent, so they cannot disagree).
#[cfg(test)]
struct HeroRects {
    play: Rect,
    disc: Option<Rect>,
    info: Rect,
}

#[cfg(test)]
fn hero_rects(measure: &dyn Measure, item: &PmsMovie, label: &std::ffi::CStr, inline_progress: bool) -> HeroRects {
    // One row: Play, the watchlist disc when the title has one (absent: no room, no gap), Info —
    // each exactly one gap after the one before it, measured between the visible marks
    // ([`plx_appkit::hero_layout::flat_row`]).
    let has_disc = disc_hex(item).is_some();
    let items = [
        Item::new(if inline_progress {
            Button::progress_pill_width(measure, label, theme::size::BODY, Icon::Play).max(theme::hero::PLAY_MIN_W)
        } else {
            plx_appkit::hero_layout::play_width(measure, label)
        }),
        if has_disc { Item::new(HERO_CTRL_D) } else { Item::absent() },
        Item::new(HERO_CTRL_D),
    ];
    let row = plx_appkit::hero_layout::flat_row(&items);
    let at = |i: usize| {
        let (x, w) = row.span(i).expect("a control of the row is present");
        Rect::new(x, HERO_ROW_Y, w, HERO_CTRL_D)
    };
    HeroRects { play: at(0), disc: has_disc.then(|| at(1)), info: at(2) }
}

/// The Play pill's rect: the old slide's width rule, integer-snapped so the
/// pill never shimmers between posters, at [`PLAY_Y`].
fn play_rect(measure: &dyn Measure, label: &std::ffi::CStr, inline_progress: bool) -> Rect {
    let w = if inline_progress {
        Button::progress_pill_width(measure, label, theme::size::BODY, Icon::Play)
            .max(theme::hero::PLAY_MIN_W)
    } else {
        plx_appkit::hero_layout::play_width(measure, label)
    };
    Rect::new(MARGIN_X, PLAY_Y, w.ceil(), HERO_CTRL_D)
}

fn card_x(style: &RowStyle, col: usize, scroll: f32) -> f32 {
    MARGIN_X + col as f32 * (style.w + style.gap) - scroll
}
#[cfg(test)]
fn col_at(x: f32, scroll: f32, count: usize) -> Option<usize> {
    (0..count).find(|&col| {
        let left = card_x(&RowStyle::HOME, col, scroll);
        x >= left && x <= left + CARD_W
    })
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum HomeRowKind {
    Deck,
    Live,
    Poster,
}

fn row_kind(identity: &HomeHubIdentity) -> HomeRowKind {
    if *identity == HomeHubIdentity::ContinueWatching {
        HomeRowKind::Deck
    } else if is_live_hub(identity) {
        HomeRowKind::Live
    } else {
        HomeRowKind::Poster
    }
}

fn kind_style(kind: HomeRowKind) -> &'static RowStyle {
    match kind {
        HomeRowKind::Deck => &RowStyle::HOME,
        HomeRowKind::Live => &RowStyle::CHANNEL,
        HomeRowKind::Poster => &RowStyle::HOME,
    }
}

/// **The row style a hub's shelf is drawn in**: every library hub — Continue Watching
/// included — is a portrait poster shelf ([`RowStyle::HOME`], 250×375: more titles across
/// the panel than landscape stills, and the poster is the art a viewer recognises); only
/// Live TV's Recent channels row uses 250×140 channel plates ([`RowStyle::CHANNEL`]).
fn style_of(identity: &HomeHubIdentity) -> &'static RowStyle {
    kind_style(row_kind(identity))
}
fn heading_y(row_y: f32, lift: f32) -> f32 {
    row_y - TITLE_DY - lift
}
/// The caption policy a shelf here follows: the stored Under posters setting, and for the Continue
/// Watching row (`deck`) [`deck_policy`](crate::registry::captions::deck_policy) (its progress line always shows under the poster).
fn shelf_policy(deck: bool, policy: plx_ui::caption_policy::CaptionPolicy) -> plx_ui::caption_policy::CaptionPolicy {
    if deck { return crate::registry::captions::deck_policy(&policy) }
    policy
}
fn is_live_hub(identity: &HomeHubIdentity) -> bool {
    matches!(identity, HomeHubIdentity::Identifier { id, .. } if id.as_ref() == plx_data::livetv::LIVE_TV_HUB)
}
fn kind_policy(kind: HomeRowKind, policy: plx_ui::caption_policy::CaptionPolicy) -> plx_ui::caption_policy::CaptionPolicy {
    match kind {
        HomeRowKind::Live => crate::registry::captions::live_tv_policy(),
        HomeRowKind::Deck => crate::registry::captions::deck_policy(&policy),
        HomeRowKind::Poster => policy,
    }
}
fn hub_policy(identity: &HomeHubIdentity, policy: plx_ui::caption_policy::CaptionPolicy) -> plx_ui::caption_policy::CaptionPolicy {
    kind_policy(row_kind(identity), policy)
}
fn live_clock_stamp(view: Option<plx_data::livetv::LiveTvView<'_>>, wall: Option<plx_ui::fmt::Wall>) -> u64 {
    let (Some(view), Some(wall)) = (view, wall) else { return 0 };
    view.recent.iter().fold(0xcbf2_9ce4_8422_2325_u64, |acc, c| {
        (acc ^ plx_ui::fmt::phase(c.airings.begins_at(), c.airings.ends_at(), wall.unix_s()).stamp())
            .wrapping_mul(0x0100_0000_01b3)
    })
}
/// The focused shelf's caption band (0 / 80 / 112 px) under [`shelf_policy`]: the height the shelf
/// reserves, opens and reveals by (`Shelf::set_caption_policy`).
fn band_h_of(deck: bool, policy: plx_ui::caption_policy::CaptionPolicy) -> f32 {
    plx_ui::caption_policy::band_h(&shelf_policy(deck, policy))
}
/// How far the focused band carries the rows below it down: the band of the shelf holding focus
/// (`deck` when it is the Continue Watching deck), per shelf and never per tile.
fn band_open_of(deck: bool, policy: plx_ui::caption_policy::CaptionPolicy) -> f32 {
    ui_cards::band_open_for(band_h_of(deck, policy))
}
/// How far the document runs on under the last shelf's band, past the bottom margin
/// ([`ShelfColumn::max_scroll`]).
const DOCUMENT_END_PAD: f32 = 60.0;

/// **Home's shelf column: the page's rows stacked, each at its OWN pitch** (the Continue Watching
/// row of stills and Live TV channel plates are shorter than a poster shelf,
/// [`RowStyle::pitch_fixed`]). `kind_of(i)` says which style and caption band row `i` uses. Every
/// number here is the shared rule over those pitches ([`ui_cards::settled_top_by`],
/// [`ui_cards::grid_rest_scroll_at`]); the page and its tests read this one type, never a
/// uniform-pitch copy of it.
struct ShelfColumn<K: Fn(usize) -> HomeRowKind> {
    rows: usize,
    policy: plx_ui::caption_policy::CaptionPolicy,
    kind_of: K,
}

impl<K: Fn(usize) -> HomeRowKind> ShelfColumn<K> {
    /// The row style row `row`'s shelf is drawn in ([`style_of`]).
    fn style(&self, row: usize) -> &'static RowStyle {
        kind_style((self.kind_of)(row))
    }

    /// **The SETTLED top of shelf `row`**, with `band_row`'s band open by `open` and every other
    /// shelf collapsed.
    fn top(&self, row: usize, band_row: Option<usize>, open: f32) -> f32 {
        ui_cards::settled_top_by(row, band_row, open, |i| self.style(i).pitch_fixed())
    }

    /// **The scroll a focused shelf RESTS at: the Library's rest rule** (`poster_grid::rest_scroll`,
    /// `ui_cards::grid_rest_scroll_at`): the shelf's top comes to `GRID_TOP_Y`, the first shelf's
    /// own resting line, and the document's end holds the last shelves lower. Every shelf above it
    /// has scrolled off, so no heading but the focused one stands in the top band.
    ///
    /// It was the NEAREST scroll that showed the focused shelf with its caption band open
    /// (`ui_cards::reveal` between a `lo` and the shelf's top): Down came to rest at `lo`, which is
    /// the caption's reach short of the bottom margin, so the focused shelf's y followed the Under
    /// posters band (531 / 563 / 603 for 112 / 80 / 0) and the heading of the shelf above rested at
    /// 22 / 54 / 94 with it, under the account chip at the two smaller bands, while Up came to rest
    /// at the shelf's top. A rest that depends on the band and on the direction of the last move is
    /// not a rest a heading can be kept out of the chrome by.
    ///
    /// Continue Watching is a portrait poster row like the rest, too tall to share the
    /// grid page with the shelf under it, so no row gets a shallower rest: one rule.
    fn rest(&self, row: usize) -> f32 {
        // The shelf rests at [`PREVIEW_REST_Y`], below the sticky focus-preview header, not
        // at `GRID_TOP_Y` under the top bar: that much less scroll, never past either end.
        let at_grid_top = ui_cards::grid_rest_scroll_at(row, self.top(row, None, 0.0), self.max_scroll());
        // Negative for the first shelf: the header stands in the document space
        // above it, so its rest scrolls the document down by that much.
        let below_header = at_grid_top - (PREVIEW_REST_Y - GRID_TOP_Y);
        // …but never so little scroll that the focused shelf's caption block falls past
        // the bottom overscan edge (the shelf under a taller deck, near the document end).
        // Not floored at 0: the first shelf's floor is negative (its caption
        // block fits whole under the header), and flooring it pinned row 0
        // at `GRID_TOP_Y`, posters over the header copy (owner, 2026-12-15).
        let caption_floor = GRID_TOP_Y + self.top(row, Some(row), band_open_of(false, self.policy))
            + CARD_DY + self.style(row).h + ui_cards::TileLabel::height(true)
            - (SCR_H - MARGIN_Y);
        below_header.max(caption_floor.min(at_grid_top))
    }

    /// The document's end, with the LAST shelf's band open.
    fn max_scroll(&self) -> f32 {
        let n = self.rows.max(1);
        let last_open = ui_cards::band_open_for(plx_ui::caption_policy::band_h(&kind_policy((self.kind_of)(n - 1), self.policy)));
        let h = self.top(n, Some(n - 1), last_open);
        (h - (SCR_H - CONTENT_Y) + DOCUMENT_END_PAD).max(0.0)
    }
}

fn wash_corners(hero: Option<&PmsMovie>, grid: [[f32; 4]; 4], snap: f32) -> [[f32; 4]; 4] {
    let hero = hero
        .filter(|m| m.has_blur)
        .map(|m| AmbientWash::keyed(m.blur, HERO_WASH_W))
        .unwrap_or([theme::SURFACE_APP; 4]);
    let t = snap.clamp(0.0, 1.0);
    std::array::from_fn(|i| theme::mix(hero[i], grid[i], t))
}
fn wash_hidden(snap: f32, art: f32, outgoing: Option<f32>) -> bool {
    snap <= 0.005 && art > 0.995 && outgoing.map(|a| a > 0.995).unwrap_or(true)
}
fn reveal(tex: u32, spring: &Spring) -> f32 {
    if tex == 0 {
        0.0
    } else {
        spring.pos
    }
}
fn art_rect(tex: (u32, f32, f32), snap: f32, dx: f32) -> Rect {
    Rect::new(dx, -snap * (SCR_H - 120.0), SCR_W, SCR_H).cover(tex.1, tex.2)
}
fn backdrop_art(p: Painter, tex: (u32, f32, f32), snap: f32, dx: f32, alpha: f32) {
    if tex.0 == 0 || alpha <= 0.01 || !on_axis(dx, SCR_W, SCR_W, 0.0) {
        return;
    }
    p.tex(
        tex.0,
        art_rect(tex, snap, dx),
        0.0,
        theme::with_a(theme::TINT_WHITE, alpha * (1.0 - snap)),
    );
}
/// The un-sliding hero art as the layer [`AmbientWash::draw_ground`] carries — exactly what
/// [`backdrop_art`] would have drawn at `dx = 0`, down to its skip (a texture of 0 draws no art).
fn hero_art(tex: (u32, f32, f32), snap: f32, alpha: f32) -> plx_ui::widgets::WashArt {
    plx_ui::widgets::WashArt {
        tex: if alpha <= 0.01 { 0 } else { tex.0 },
        rect: art_rect(tex, snap, 0.0),
        uv: plx_gfx::gfx::UV_FULL,
        tint: theme::with_a(theme::TINT_WHITE, alpha * (1.0 - snap)),
    }
}
/// The show an episode card belongs to: `None` for a movie, a season, a collection or an episode
/// that names no show (the cards that have no "next one" to follow).
fn show_of(item: &PmsMovie) -> Option<&str> {
    (item.kind == 3 && !item.show_rk.is_empty()).then_some(item.show_rk.as_str())
}
fn hero_logo_source(item: &PmsMovie) -> &str {
    item.logo.as_deref().unwrap_or_else(|| {
        if item.kind == 3 && !item.show_rk.is_empty() {
            &item.show_rk
        } else {
            &item.rk
        }
    })
}
#[cfg(test)]
fn prefetch_order(cur: i32, n: i32, out: &mut [i32; 2 * HERO_PREFETCH]) -> usize {
    if n <= 1 {
        return 0;
    }
    let cur = cur.rem_euclid(n);
    let mut count = 0;
    for distance in 1..=HERO_PREFETCH as i32 {
        for step in [distance, -distance] {
            let index = (cur + step).rem_euclid(n);
            if index != cur && !out[..count].contains(&index) {
                out[count] = index;
                count += 1;
            }
        }
    }
    count
}
/// Is the billboard up, so its neighbours' backdrops are held ([`HomeScreen::prefetch`])?
#[cfg(test)]
fn neighbours_armed(snap: f32) -> bool {
    snap < 0.05
}
/// …and is it also settled, so the neighbours' logos may be warmed?
#[cfg(test)]
fn prefetch_armed(snap: f32, sliding: bool) -> bool {
    neighbours_armed(snap) && !sliding
}

/// The copy beneath the title. Playback progress lives in the action row.
enum HeroLine<'a> {
    Premise(&'a str),
    Metadata { identity: String, date: String, length: String, genres: String, score: String, quality: Option<String>, range: Option<&'static str>, rating: &'a str },
}

fn hero_resumes(hero: &PmsMovie) -> bool {
    plx_data::metadata::resume_ns(hero.resume_ms, hero.dur_ns / 1_000_000) > 0
}

fn hero_action(hero: &PmsMovie) -> (std::borrow::Cow<'static, std::ffi::CStr>, Option<f32>) {
    use std::borrow::Cow;
    let resumes = hero_resumes(hero);
    if resumes {
        if let Some(progress) = tile_facts::resume_of(hero) {
            if let Ok(label) = std::ffi::CString::new(plx_ui::fmt::remaining_duration(progress.left_ms)) {
                return (Cow::Owned(label), Some(progress.frac));
            }
        }
    }
    (Cow::Borrowed(plx_appkit::hero_layout::play_label(resumes)), None)
}

fn hero_line(hero: &PmsMovie) -> Option<HeroLine<'_>> {
    use plx_data::pms::{KIND_EPISODE, KIND_MOVIE, KIND_SHOW};
    use plx_os::i18n::msg;
    use plx_ui::fmt;
    let is_episode = hero.kind == KIND_EPISODE;
    let is_show = hero.kind == KIND_SHOW;
    // A movie, a show and an episode read their identity band whatever their watch state: the
    // owner expects "Movie • Year • Length" on every one (v0.10.0 rc1 — a watched film showed its
    // plot instead). Only the kinds with no such band (a season, a collection) read a premise.
    if hero.kind == KIND_MOVIE || is_show || is_episode {
        let identity = match hero.kind {
            KIND_EPISODE => {
                let address = fmt::episode_address(i64::from(hero.season_index), i64::from(hero.ep_index));
                if address.is_empty() && hero.title.trim() != hero_title(hero).trim() {
                    hero.title.trim().into()
                } else {
                    address
                }
            }
            KIND_SHOW => msg::browse_kind_tv_show().into(),
            _ => msg::browse_kind_movie().into(),
        };
        let year = i64::from(hero.year);
        let date = fmt::hero_date(if is_episode { &hero.aired } else { "" }, year);
        let ms = hero.dur_ns / 1_000_000;
        let length = if ms >= 60_000 {
            fmt::duration(ms)
        } else if is_show && hero.child_count > 0 {
            msg::browse_detail_seasons(hero.child_count)
        } else {
            String::new()
        };
        let genres = if is_episode {
            String::new()
        } else {
            [hero.genre.as_deref(), hero.secondary_genre.as_deref()].into_iter()
                .flatten().map(str::trim).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", ")
        };
        let quality = if is_show { None } else {
            hero.video_resolution.as_deref().and_then(|resolution| fmt::resolution(resolution, 0, 0))
        };
        let range = if is_show { None } else { fmt::dynamic_range(plx_base::detail_parts::DynamicRange::carried(hero.hdr, hero.dolby_vision)) };
        let rating = hero.rating.trim();
        let score = hero.audience_rating.filter(|s| *s > 0.0)
            .map_or_else(String::new, |s| fmt::decimal(f64::from(s), 1));
        if !(identity.is_empty() && date.is_empty() && length.is_empty() && genres.is_empty() && score.is_empty() && quality.is_none() && range.is_none() && rating.is_empty()) {
            return Some(HeroLine::Metadata { identity, date, length, genres, score, quality, range, rating });
        }
    }
    Some(first_sentence(&hero.summary)).filter(|s| !s.is_empty()).map(HeroLine::Premise)
}

/// The short synopsis under a metadata band: the summary's first sentence, for the kinds that
/// carry a band. A premise line already IS that sentence, so it gets no second copy.
fn hero_synopsis_text<'a>(hero: &'a PmsMovie, line: &Option<HeroLine<'a>>) -> Option<&'a str> {
    match line {
        Some(HeroLine::Metadata { .. }) => Some(first_sentence(&hero.summary)).filter(|s| !s.is_empty()),
        _ => None,
    }
}

/// The hero info area's tech-badge row height: 46px shrunk 20% (owner,
/// 2026-12-15: the format icons were too big), rounded to whole pixels.
const RATING_ROW_H: f32 = 37.0;
/// Tech-badge proportions at 80% of the original: label/micro type
/// (26/22), side padding (MD 24), inter-pill gap (SM 16), speaker icon
/// (26), corner radius (10) and outline (2).
const TECH_BADGE_LABEL: i32 = 21;
const TECH_BADGE_MICRO: i32 = 18;
const TECH_BADGE_PAD_X: f32 = 19.0;
const TECH_BADGE_GAP: f32 = 13.0;
const TECH_BADGE_ICON: f32 = 21.0;
const TECH_BADGE_ICON_GAP: f32 = 6.0;
const TECH_BADGE_RADIUS: f32 = 8.0;
const TECH_BADGE_BORDER: f32 = 1.6;

/// One tech badge: one or two lines, its outline colour, and whether it is the gold 4K.
struct TechBadge {
    lines: Vec<&'static str>,
    colour: [f32; 4],
    gold: bool,
    speaker: bool,
}

/// **The info header's tech badges**, only what the row data supports: resolution,
/// Blu-ray source, Dolby Vision/HDR, codec, audio channels, audio/subtitle languages.
/// Languages need `Stream[]` in the listing; where PMS omits it they simply don't appear.
fn tech_badges(item: &PmsMovie) -> Vec<TechBadge> {
    // A collection has no video to badge. A show/season badges from its
    // representative episode's media facts, fetched with the hubs
    // (`pms::enrich_cards`); without them the fields below are empty
    // and no badge stands.
    if item.kind == plx_data::pms::KIND_COLLECTION {
        return Vec::new();
    }
    let mut out: Vec<TechBadge> = Vec::new();
    macro_rules! push {
        ($lines:expr, $colour:expr) => {
            out.push(TechBadge { lines: $lines, colour: $colour, gold: false, speaker: false })
        };
    }
    match item.video_resolution.as_deref() {
        Some("4k") => out.push(TechBadge { lines: vec!["4K"], colour: theme::GOLD_BADGE_BORDER, gold: true, speaker: false }),
        Some("1080") => push!(vec!["1080p"], theme::TEXT_PRIMARY),
        Some("720") => push!(vec!["720p"], theme::TEXT_PRIMARY),
        _ => {}
    }
    if item.bluray {
        push!(vec!["BluRay"], theme::TECH_BLUE);
    }
    if item.dolby_vision {
        push!(vec!["Dolby", "Vision"], theme::TECH_ORANGE);
    } else if item.hdr {
        push!(vec!["HDR"], theme::TECH_ORANGE);
    }
    match item.vcodec.to_ascii_lowercase().as_str() {
        "hevc" | "h265" | "x265" => push!(vec!["H.265", "HEVC"], theme::TECH_GREEN),
        "h264" | "avc" | "x264" => push!(vec!["H.264", "AVC"], theme::TECH_GREEN),
        "av1" => push!(vec!["AV1"], theme::TECH_GREEN),
        _ => {}
    }
    if let Some(ch) = item.audio_channels {
        let label = match ch { 1 => "1.0", 2 => "2.0", 6 => "5.1", 8 => "7.1", _ => "" };
        if !label.is_empty() {
            out.push(TechBadge { lines: vec![label], colour: theme::TECH_GREY, gold: false, speaker: true });
        }
    }
    let mut langs: Vec<&str> = Vec::new();
    for code in item.audio_langs.iter().chain(item.sub_langs.iter()) {
        if !langs.contains(&code.as_str()) {
            langs.push(code.as_str());
        }
    }
    for code in langs.into_iter().take(3) {
        let (label, colour): (&'static str, [f32; 4]) = match code {
            "eng" => ("ENG", theme::TECH_RED),
            "vie" => ("VIE", theme::TECH_GREEN),
            "jpn" => ("JPN", theme::TECH_GREY),
            "kor" => ("KOR", theme::TECH_GREY),
            "chi" | "zho" => ("CHI", theme::TECH_GREY),
            _ => continue,
        };
        push!(vec![label], colour);
    }
    out
}

/// A tech pill's text width and whole width, on WHOLE pixels: the measured text
/// width is fractional, and pills laid out on fractional x shimmered by sub-pixel
/// steps between posters (owner video, 2026-12-15). The label centres in the
/// rounded-up text box, so nothing is clipped.
fn tech_badge_w(badge: &TechBadge, measure: &dyn Measure) -> (f32, f32) {
    let size = if badge.lines.len() > 1 { TECH_BADGE_MICRO } else { TECH_BADGE_LABEL };
    let text_w = badge.lines.iter()
        .map(|l| measure.width_str(l, size, true)).fold(0.0f32, f32::max)
        .ceil();
    let icon_w = if badge.speaker { TECH_BADGE_ICON + TECH_BADGE_ICON_GAP } else { 0.0 };
    (text_w, icon_w + text_w + TECH_BADGE_PAD_X * 2.0)
}

/// Draw the tech pills from `x` at row top `y`; returns the x after the last pill.
/// Coloured outline, translucent dark ground, white bold text (gold for 4K),
/// rounded ~8px; two-line badges stack their lines small. Every pill stands on
/// whole pixels ([`tech_badge_w`]).
fn draw_tech_badges(p: Painter, x: f32, y: f32, badges: &[TechBadge], measure: &dyn Measure) -> f32 {
    let mut x = x.round();
    let y = y.round();
    for badge in badges {
        let two = badge.lines.len() > 1;
        let size = if two { TECH_BADGE_MICRO } else { TECH_BADGE_LABEL };
        let (text_w, w) = tech_badge_w(badge, measure);
        let icon_w = if badge.speaker { TECH_BADGE_ICON + TECH_BADGE_ICON_GAP } else { 0.0 };
        if x + w > MARGIN_X + HERO_COL_W {
            break;
        }
        let pill = Rect::new(x, y, w, RATING_ROW_H);
        p.rrect(pill, TECH_BADGE_RADIUS, TECH_BADGE_RADIUS, theme::POSTER_BADGE_BG);
        p.rring(pill, TECH_BADGE_RADIUS, TECH_BADGE_BORDER, badge.colour);
        let mut text_x = x + TECH_BADGE_PAD_X;
        if badge.speaker {
            plx_ui::icons::draw(p, Icon::Audio,
                Rect::new(text_x, y + (RATING_ROW_H - TECH_BADGE_ICON) * 0.5, TECH_BADGE_ICON, TECH_BADGE_ICON), theme::TEXT_PRIMARY);
            text_x += icon_w;
        }
        let ink = if badge.gold { theme::GOLD_BADGE_TEXT } else { theme::TEXT_PRIMARY };
        let line_h = if two { RATING_ROW_H * 0.5 } else { RATING_ROW_H };
        for (i, line) in badge.lines.iter().enumerate() {
            if let Ok(text) = std::ffi::CString::new(*line) {
                plx_ui::label::Label::new(text.as_ptr(), size, ink).bold()
                    .h(plx_ui::label::HAlign::Center)
                    .draw(p, Rect::new(text_x, y + line_h * i as f32, text_w, line_h));
            }
        }
        x += w + TECH_BADGE_GAP;
    }
    if badges.is_empty() { x } else { x + TECH_BADGE_GAP }
}

/// Owner's locked poster-pill proportions (2026-12-15): 71x29 at a 250px
/// poster, radius 7, at most three pills, group centred on the poster's foot.
/// The pill does NOT scale with the focus pop — it is fixed-size content
/// anchored to the drawn tile (see [`poster_pill_origin`]).
const POSTER_PILL_W: f32 = 71.0;
const POSTER_PILL_H: f32 = 29.0;
const POSTER_PILL_RADIUS: f32 = 7.0;
/// Provider mark box (tomato/popcorn icon, audience circle).
const POSTER_PILL_MARK_D: f32 = 16.0;
const POSTER_PILL_MARK_GAP: f32 = 4.0;
const POSTER_PILL_VALUE_SIZE: i32 = 15;
/// IMDb/TMDB badge-ground height: 2.5% under the 16px mark box (owner,
/// 2026-12-15: shrink 2-3%, just enough for a clear inset from the pill
/// border — no more). ONE height for both badges, exactly.
const POSTER_PILL_BADGE_H: f32 = POSTER_PILL_MARK_D * 0.975;
/// Least clear space between a pill's content and its border, each side.
/// [`poster_pill_cells`] shrinks the badge grounds below
/// [`POSTER_PILL_BADGE_H`] only when a wide value would break this.
const POSTER_PILL_MIN_INSET: f32 = 3.0;

/// Snap `v` to a whole composited pixel, folding the painter's translate
/// (`offset`) in and back out — the contract text and icon masks already
/// draw under (`plx_gfx::gfx::snap`, `ui::icons::blit`).
fn snap_px(v: f32, offset: f32) -> f32 {
    plx_gfx::gfx::snap(v + offset) - offset
}

/// **Where a poster-pill group stands**: centred on the drawn tile's foot,
/// `inset` above its bottom edge, with the origin snapped to whole
/// composited pixels.
///
/// The tile's drawn rect is the focus-pop spring's output (scale 1.0-1.09)
/// plus the shelf's scroll spring, so its foot and centre cross fractional
/// pixels every frame of a focus move. The pills themselves are fixed-size
/// 1:1 content: their icon masks and glyphs snap to whole pixels inside
/// their own draws, while an unsnapped pill ground/ring glides sub-pixel —
/// the mark visibly steps and shimmers against its own pill ("shakes/
/// blurs"). Snapping the group origin (the pill size, gap and stride are
/// already whole pixels, so every pill in the group lands whole) makes the
/// whole pill move together in 1px steps, at most half a pixel from the
/// ideal centred/foot position, and keeps every edge and texel sharp. The
/// pill is deliberately NOT drawn at the tile's fractional scale, and not
/// pinned to the settled focused rect either: it follows the drawn foot, so
/// it never floats off a still-growing tile or sinks into a shrinking one.
fn poster_pill_origin(poster: Rect, total_w: f32, inset: f32, dx: f32, dy: f32) -> (f32, f32) {
    (
        snap_px(poster.x + (poster.w - total_w) * 0.5, dx),
        snap_px(poster.y + poster.h - inset - POSTER_PILL_H, dy),
    )
}

/// A pill group's cells — `(mark, value text, content width)` per pill, at
/// most three — and the ONE badge-ground height its IMDb/TMDB badges draw
/// at. That height is [`POSTER_PILL_BADGE_H`] unless a badge pill's content
/// would come within [`POSTER_PILL_MIN_INSET`] of the pill border (a wide
/// value in a wide font), in which case both badge grounds shrink together
/// in small steps until the inset holds: the yellow/blue grounds never
/// touch or overflow the border, and their heights stay exactly equal.
fn poster_pill_cells(
    badges: &[(Option<plx_data::metadata::RatingArt>, String)],
    measure: &dyn Measure,
) -> (Vec<(Option<plx_data::metadata::RatingArt>, std::ffi::CString, f32)>, f32) {
    use plx_data::metadata::RatingArt as A;
    let build = |badge_h: f32| {
        let mut cells = Vec::new();
        for (art, badge) in badges.iter().take(3) {
            let Ok(text) = std::ffi::CString::new(badge.as_str()) else { continue };
            let mark_w = match art {
                Some(A::Imdb) => plx_ui::widgets::imdb_badge_w(badge_h, measure) + POSTER_PILL_MARK_GAP,
                Some(A::Tmdb) => plx_ui::widgets::tmdb_badge_w(badge_h, measure) + POSTER_PILL_MARK_GAP,
                Some(a) if !super::registry::captions::rating_mark(*a).is_empty() =>
                    POSTER_PILL_MARK_D + POSTER_PILL_MARK_GAP,
                _ => 0.0,
            };
            let content_w = mark_w + measure.width(&text, POSTER_PILL_VALUE_SIZE, true);
            cells.push((*art, text, content_w));
        }
        cells
    };
    let max_content = POSTER_PILL_W - POSTER_PILL_MIN_INSET * 2.0;
    let mut badge_h = POSTER_PILL_BADGE_H;
    let mut cells = build(badge_h);
    while badge_h > 10.0
        && cells.iter().any(|(art, _, w)| matches!(art, Some(A::Imdb | A::Tmdb)) && *w > max_content)
    {
        badge_h -= 0.2;
        cells = build(badge_h);
    }
    (cells, badge_h)
}

/// **A poster's rating pills**: the full provider scores (`Rating[]`,
/// enriched onto the card by `pms::enrich_cards`) when the card carries
/// them, else the flat rating pair the hub row already carries
/// (`sort_info.rating`/`rating_image` for the critic score,
/// `audience_rating`/`audience_image` for the audience one). The flat
/// pair alone loses providers Detail shows — Spider-Man's RT tomato
/// behind an IMDb/TMDB pair — which is why the array wins. IMDb quotes
/// out of ten; Rotten Tomatoes (critic tomato, audience popcorn) and
/// TMDB quote percentages. Only scores the server sent appear: a
/// critic score whose provider image is missing or unknown is not
/// badged (its units would be a guess), while an audience score with
/// no image still reads as the audience's own number. At most three
/// pills, priority: IMDb, audience, Rotten Tomatoes, then TMDB.
fn poster_rating_badges(item: &PmsMovie) -> Vec<(Option<plx_data::metadata::RatingArt>, String)> {
    use plx_data::metadata::RatingArt as A;
    use plx_ui::fmt::RatingScale;
    // (priority rank, mark, label) — one pill per rank.
    let mut ranked: Vec<(u8, Option<A>, String)> = Vec::new();
    let push = |art: Option<A>, value: f64, critic: bool, ranked: &mut Vec<(u8, Option<A>, String)>| {
        if !value.is_finite() || value <= 0.0 { return; }
        // The mark IS the provider for RT (tomato / popcorn, drawn as
        // the gold-circle audience "m"); IMDb and TMDB carry name badges.
        let (rank, label) = match art {
            Some(A::Imdb) => (0, plx_ui::fmt::rating_score(RatingScale::OutOfTen, value)),
            Some(A::PopcornUpright | A::PopcornSpilled) =>
                (1, plx_ui::fmt::rating_score(RatingScale::Percent, value)),
            Some(A::TomatoFresh | A::TomatoCertified | A::TomatoRotten) =>
                (2, plx_ui::fmt::rating_score(RatingScale::Percent, value)),
            Some(A::Tmdb) => (3, plx_ui::fmt::rating_score(RatingScale::Percent, value)),
            None if !critic => (4, format!("Aud {}", plx_ui::fmt::rating_score(RatingScale::OutOfTen, value))),
            None => return,
        };
        if !ranked.iter().any(|(r, _, _)| *r == rank) {
            ranked.push((rank, art, label));
        }
    };
    if !item.ratings.is_empty() {
        for rating in &item.ratings {
            push(Some(rating.art), rating.value, rating.critic, &mut ranked);
        }
    } else {
        let info = item.sort_info.as_ref();
        let slots = [
            (info.and_then(|i| i.rating), info.map_or("", |i| i.rating_image.as_str()), true),
            (item.audience_rating.map(f64::from), info.map_or("", |i| i.audience_image.as_str()), false),
        ];
        for (value, image, critic) in slots {
            if let Some(value) = value {
                push(A::from_image(image), value, critic, &mut ranked);
            }
        }
    }
    ranked.sort_by_key(|(rank, _, _)| *rank);
    ranked.truncate(3);
    ranked.into_iter().map(|(_, art, label)| (art, label)).collect()
}

/// **Home's hero text** (owner's board CW-13 v2, plus the focus preview's info): the title
/// (clearLogo, or its typed fallback), the metadata band beneath it, and the short synopsis
/// under that. The identity band is one line in reading ink. A premise can wrap.
fn hero_content(hero: &PmsMovie, p: Painter, dx: f32, measure: &dyn Measure) {
    if !on_axis(
        MARGIN_X + dx,
        HERO_COL_W,
        SCR_W,
        0.0,
    ) {
        return;
    }
    let (stack, line) = hero_ladder(hero);
    HeroLogo::new(hero.sid.raw(), hero_logo_source(hero), &hero_title(hero), LogoRung::Hero)
        .draw(p, hero_title_band(&stack), measure);
    let Some(block) = stack.block else { return };
    let synopsis = hero_synopsis_text(hero, &line);
    match line {
        Some(HeroLine::Metadata { identity, date, length, genres, score, quality, range, rating }) => {
            let r = Rect::new(MARGIN_X, block.y, HERO_COL_W, HOME_LABEL_H);
            let _ = (quality, range, &score);
            plx_ui::widgets::hero_metadata(p, r, &[&identity, &date, &length, &genres], None, None, rating, measure);
            // Tech badges only under the metadata band (owner, 2026-12-15:
            // rating pills live on the poster, not in the header). The badge row
            // is RESERVED whether or not this item has badges, and the synopsis
            // stands at its fixed slot below it: a row that appears and vanishes
            // between posters shook the copy up and down (owner video, 2026-12-15).
            let tech = tech_badges(hero);
            let below = block.y + HOME_LABEL_H + theme::space::SM;
            if !tech.is_empty() {
                draw_tech_badges(p, MARGIN_X, below, &tech, measure);
            }
            if let Some(synopsis) = synopsis {
                home_synopsis(synopsis).draw(p, Rect::new(
                    MARGIN_X, below + RATING_ROW_H + theme::space::SM,
                    theme::hero::HOME_SYNOPSIS_W, 0.0));
            }
        }
        Some(HeroLine::Premise(premise)) => {
            home_synopsis(premise).draw(p, Rect::new(MARGIN_X, block.y, theme::hero::HOME_SYNOPSIS_W, 0.0));
        }
        None => {}
    }
}

/// The title Home's hero shows: an episode's SHOW (the clearLogo is the show's), a season's
/// show plus its own name ("Phàm Nhân · Season 1" — a bare "Season 1" names nothing), else
/// the item's own.
fn hero_title(hero: &PmsMovie) -> Cow<'_, str> {
    if hero.kind == 3 && !hero.show_title.is_empty() {
        Cow::Borrowed(&hero.show_title)
    } else if hero.kind == plx_data::pms::KIND_SEASON && !hero.show_title.is_empty()
        && !hero.title.is_empty() && hero.title.trim() != hero.show_title.trim()
    {
        Cow::Owned(format!("{} · {}", hero.show_title.trim(), hero.title.trim()))
    } else {
        Cow::Borrowed(&hero.title)
    }
}

/// The hero info block's FIXED height: the metadata line, the tech-badge row and
/// two synopsis lines, reserved whole for every item whether it fills them or not.
const HOME_BLOCK_H: f32 = HOME_LABEL_H
    + theme::space::SM
    + RATING_ROW_H
    + theme::space::SM
    + HOME_LABEL_H * theme::hero::HOME_SYNOPSIS_LINES as f32;

/// **Home's hero ladder for one hero** and the line it stands on ([`hero_line`]): the
/// one place the block's height is decided, which [`hero_content`] draws on. The
/// height is [`HOME_BLOCK_H`] for EVERY item — metadata or premise, badges or none,
/// one synopsis line or two. It used to be measured per item, so the title, metadata,
/// badges and synopsis all re-laid themselves between posters and the header copy
/// shook while the backdrop stood still (owner video, 2026-12-15). Shorter copy
/// leaves air at the block's foot; nothing moves.
fn hero_ladder(hero: &PmsMovie) -> (plx_ui::landing_hero::HomeStack, Option<HeroLine<'_>>) {
    let line = hero_line(hero);
    (home_rows(hero_logo::band_h(LogoRung::Hero), Some(HOME_BLOCK_H)), line)
}

/// The column the title (clearLogo or typed) is bottom-anchored in, on [`hero_ladder`]'s rung.
fn hero_title_band(stack: &plx_ui::landing_hero::HomeStack) -> Rect {
    Rect::new(MARGIN_X, stack.title.y, HERO_COL_W, stack.title.h)
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod placeholder_tests;
#[cfg(test)]
pub(crate) mod cards_harness; // Tier 2 card conformance (cards_conformance_tests.rs)

/// The cards a landing removed, each under the element it had, in the order the shelf names them
/// (`Shelf::ghost_keys`); a card the screen did not keep is `None` and is not drawn.
struct GhostCards<'a> {
    cards: Vec<Option<&'a (u32, Arc<PmsMovie>)>>,
}

impl GhostCards<'_> {
    fn item(&self, i: usize) -> Option<&PmsMovie> {
        self.cards.get(i).copied().flatten().map(|(_, movie)| &**movie)
    }

    fn facts(&self, i: usize) -> Option<plx_ui::tile::TileFacts<'_>> {
        self.item(i).map(tile_facts::of)
    }
}

impl<H: HomeLike> CardSource<H> for GhostCards<'_> {
    fn len(&self) -> usize {
        self.cards.len()
    }
    /// The card's own element; a ghost is never focused, pressed or registered, so nothing asks.
    fn elem(&self, i: usize) -> u32 {
        self.cards.get(i).copied().flatten().map_or(0, |(elem, ..)| *elem)
    }
    fn index_of(&self, e: &u32) -> Option<usize> {
        self.cards.iter().position(|c| c.is_some_and(|(elem, ..)| elem == e))
    }
    fn art(&self, i: usize) -> Art<'_> {
        Art::Poster(self.facts(i))
    }
    fn label(&self, _i: usize) -> ui_cards::TileLabel {
        ui_cards::TileLabel::default()
    }
    fn progress(&self, i: usize) -> Option<f32> {
        self.item(i).and_then(PmsMovie::resume_frac)
    }
    fn loaded(&self, i: usize) -> bool {
        self.item(i).is_some_and(|item| !item.rk.is_empty())
    }
}

/// One row's cards, as `cards::Shelf` reads them: the published hub's items under the elements
/// the page interned for them. The screen keeps the heading, the vertical flow, the focus groups,
/// the dive and every press action.
struct HomeCards<'s, 'v, 'l> {
    home: &'s HomeScreen,
    view: HubsView<'v>,
    live: Option<plx_data::livetv::LiveTvView<'l>>,
    wall: Option<plx_ui::fmt::Wall>,
    row: usize,
    /// How the row's stops treat a passing pointer (one answer for the row, it shares one y).
    hover: Hover,
    paging: bool,
}

impl<'s, 'v, 'l> HomeCards<'s, 'v, 'l> {
    fn item(&self, i: usize) -> Option<&'v PmsMovie> {
        self.home.item_at(self.view, self.row, i)
    }
}

impl<'s, 'v, 'l> HomeCards<'s, 'v, 'l> {
    /// Is this row the Continue Watching row (portrait posters, like every library row)?
    fn deck(&self) -> bool {
        self.home.rows.get(self.row).is_some_and(|r| r.identity == HomeHubIdentity::ContinueWatching)
    }

    /// Is this row Live TV's Recent channels shelf?
    fn live(&self) -> bool {
        self.home.rows.get(self.row).is_some_and(|r| is_live_hub(&r.identity))
    }

    fn channel(&self, i: usize) -> Option<&'l plx_data::livetv::Channel> {
        let lv = self.live?;
        let item = self.item(i)?;
        let (dvr, channel) = plx_data::livetv::live_channel_of(item)?;
        if let Some(ch) = lv.recent.get(i).filter(|ch| ch.sid == item.sid && ch.dvr == dvr && ch.channel == channel) {
            return Some(ch);
        }
        lv.channels.iter().find(|ch| ch.sid == item.sid && ch.dvr == dvr && ch.channel == channel)
    }

    /// Is card `i` the row's trailing "Xem thêm" tile?
    fn is_tile(&self, i: usize) -> bool {
        self.home.rows.get(self.row).is_some_and(|r| r.see_more.is_some() && i == r.elems.len())
    }

    fn facts<'a>(&self, i: usize) -> Option<plx_ui::tile::TileFacts<'a>>
    where
        's: 'a,
        'v: 'a,
    {
        self.item(i).map(tile_facts::of)
    }
}

impl<H: HomeLike> CardSource<H> for HomeCards<'_, '_, '_> {
    fn more(&self) -> bool {
        // A tiled row never pages (see `update_grid`): the tile is its door.
        self.paging
            && self.home.rows.get(self.row).is_some_and(|r| r.see_more.is_none())
            && self.home.hub(self.view, self.row).is_some_and(|hub| hub.more)
    }
    fn page_epoch(&self) -> u32 {
        self.home.hub(self.view, self.row).map_or(0, |hub| hub.epoch)
    }
    /// The rows change only when a publication is projected.
    fn revision(&self) -> Option<u64> {
        self.home.projected_generation.map(|_| self.home.projection_epoch)
    }
    /// The placeholder rule is not the paging rule: a row that continues shows it whether or not
    /// focus is near the edge that asks.
    fn more_after(&self) -> bool {
        self.home.rows.get(self.row).is_some_and(|r| r.see_more.is_none())
            && self.home.hub(self.view, self.row).is_some_and(|hub| hub.more)
    }
    fn more_before(&self) -> bool {
        self.home.hub(self.view, self.row).is_some_and(|hub| hub.offset > 0)
    }
    fn len(&self) -> usize {
        self.home.rows.get(self.row).map_or(0, |r| r.row_len())
    }

    /// The window's server offset plus the card's place in it.
    fn global(&self, i: usize) -> usize {
        self.home.hub(self.view, self.row).map_or(0, |hub| hub.offset) + i
    }

    fn elem(&self, i: usize) -> u32 {
        self.home.rows.get(self.row).and_then(|r| r.elem_at_col(i)).unwrap_or_default()
    }

    fn index_of(&self, e: &u32) -> Option<usize> {
        if self.home.rows.get(self.row).is_some_and(|r| r.see_more.is_some() && see_more_elem(r.group) == *e) {
            return self.home.rows.get(self.row).map(|r| r.elems.len());
        }
        self.home.item_col(self.row, *e)
    }

    /// The card's ratingKey: what a by-id press names to stay on the title it read.
    fn subject(&self, i: usize) -> Option<Cow<'_, str>> {
        if self.is_tile(i) { return None; }
        self.item(i).map(|m| Cow::Borrowed(m.rk.as_str()))
    }

    /// The item's own title; the tile's is its label.
    fn a11y_title(&self, i: usize) -> Option<Cow<'_, str>> {
        if self.is_tile(i) { return Some(Cow::Borrowed(SEE_MORE_LABEL)); }
        self.item(i).map(|m| Cow::Borrowed(m.title.as_str()))
    }

    /// The card the PICTURE shows focused: none until the dive has made the shelves the picture,
    /// and the card the page came from while the dive back to the billboard still shows them.
    fn focus_index(&self, e: &u32) -> Option<usize> {
        if self.home.snap.pos <= 0.5 && !self.home.holds_page(self.row) {
            return None;
        }
        <Self as CardSource<H>>::index_of(self, &self.home.activation_elem(*e))
    }

    fn art(&self, i: usize) -> Art<'_> {
        if self.is_tile(i) {
            // The plate the overlay paints the tile's face on, at the row's poster size.
            return Art::Poster(None);
        }
        if self.live() {
            if let Some(ch) = self.channel(i) {
                return Art::Channel { sid: ch.sid.raw(), logo: &ch.thumb, number: &ch.vcn, name: &ch.name };
            }
            if let Some(item) = self.item(i) {
                let number = item.title.strip_suffix(&item.summary).map(str::trim).unwrap_or("");
                return Art::Channel { sid: item.sid.raw(), logo: &item.thumb, number, name: &item.summary };
            }
            return Art::Poster(None);
        }
        Art::Poster(self.facts(i))
    }

    /// A poster's label block; Continue Watching's carries its progress state line
    /// (`shelf_label`'s `is_continue`, worded by `deck_policy`).
    fn label(&self, i: usize) -> ui_cards::TileLabel {
        let Some(item) = self.item(i) else { return ui_cards::TileLabel::default() };
        if self.live() {
            if let Some(ch) = self.channel(i) {
                return crate::registry::captions::recent_channel_label(ch, self.wall);
            }
            return if !item.show_title.is_empty() {
                crate::registry::captions::live_label(plx_os::i18n::msg::browse_livetv_recent_on_now(&item.show_title), None)
            } else {
                crate::registry::captions::live_label(item.summary.clone(), None)
            };
        }
        crate::registry::captions::shelf_label(&self.home.caption_policy, item, self.deck())
    }

    /// A poster wears the resume bar through the shelf; Live TV channel plates carry none.
    fn progress(&self, i: usize) -> Option<f32> {
        if self.live() { return None }
        self.item(i).and_then(PmsMovie::resume_frac)
    }

    /// A card has landed once it has a rating key; the ring's placeholder slot is an empty movie.
    fn loaded(&self, i: usize) -> bool {
        self.is_tile(i) || self.item(i).is_some_and(|item| !item.rk.is_empty())
    }

    /// The tile holds no item menu: a hold on it is inert.
    fn holdable(&self, i: usize) -> bool {
        !self.is_tile(i)
    }

    /// The "Xem thêm" tile's face: a panel plate at the card's own rect and radius, a big
    /// "+" over the label, centred — the same size as every poster in the row.
    fn overlay(&self, p: Painter, i: usize, tile: &ui_cards::Tile, _measure: &dyn Measure) {
        if !self.is_tile(i) {
            return;
        }
        let rect = tile.rect;
        p.rrect(rect, tile.radius, tile.radius, theme::SURFACE_PANEL);
        // A big "+" over the label, centred as one block.
        let glyph = (rect.w * 0.30).min(76.0);
        let bar = (glyph * 0.16).max(6.0);
        let cx = rect.x + rect.w * 0.5;
        let cy = rect.y + rect.h * 0.5 - glyph * 0.5 - theme::space::SM;
        p.rrect(Rect::new(cx - glyph * 0.5, cy - bar * 0.5, glyph, bar), bar * 0.5, bar * 0.5, theme::TEXT_PRIMARY);
        p.rrect(Rect::new(cx - bar * 0.5, cy - glyph * 0.5, bar, glyph), bar * 0.5, bar * 0.5, theme::TEXT_PRIMARY);
        if let Ok(text) = std::ffi::CString::new(SEE_MORE_LABEL) {
            plx_ui::label::Label::new(text.as_ptr(), theme::size::BODY, theme::TEXT_PRIMARY).bold()
                .h(plx_ui::label::HAlign::Center)
                .draw(p, Rect::new(rect.x, rect.y + rect.h * 0.5, rect.w, theme::size::BODY as f32 * 1.6));
        }
    }

    fn hover(&self, _i: usize) -> Hover {
        self.hover
    }
}
