//! The explored map (GAM305): the ground the player has been near, in cells over the map's square,
//! saved with each save (a file beside the run's log). The big map (the map key) is fitted to what
//! is explored and greys the rest; it marks the player's goal, the followed body and the named
//! viewpoints; a click on it sends the player there (click-to-go). Values in defs/render/play.toml.

use super::Play;
use crate::camera::views::Views;
use crate::defs::Defs;
use crate::ui::minimap::{Inset, Plan};
use bevy::asset::RenderAssetUsages;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use bevy::window::PrimaryWindow;

#[derive(Resource, Clone)]
pub struct Explored {
    /// cells across the map's square, and the square's half side (m)
    pub n: usize,
    pub half: f64,
    pub seen: Vec<bool>,
    pub changed: bool,
    pub fit_dirty: bool,
}

impl Explored {
    pub fn new(half: f64, cell: f64) -> Explored {
        let n = ((2.0 * half / cell).ceil() as usize).max(1);
        Explored { n, half, seen: vec![false; n * n], changed: true, fit_dirty: true }
    }
    fn cell(&self) -> f64 {
        2.0 * self.half / self.n as f64
    }
    /// whether the cell containing `p` has been explored
    pub fn is_seen(&self, p: [f64; 2]) -> bool {
        let c = self.cell();
        let i = ((p[0] + self.half) / c).floor() as i64;
        let j = ((p[1] + self.half) / c).floor() as i64;
        (0..self.n as i64).contains(&i) && (0..self.n as i64).contains(&j) && self.seen[j as usize * self.n + i as usize]
    }
    /// the cells within `r` m of a point are explored
    pub fn see(&mut self, p: [f64; 2], r: f64) {
        let c = self.cell();
        let at = |v: f64| ((v + self.half) / c).floor() as i64;
        let (i0, i1, j0, j1) = (at(p[0] - r), at(p[0] + r), at(p[1] - r), at(p[1] + r));
        for j in j0.max(0)..=j1.min(self.n as i64 - 1) {
            for i in i0.max(0)..=i1.min(self.n as i64 - 1) {
                let q = [-self.half + (i as f64 + 0.5) * c, -self.half + (j as f64 + 0.5) * c];
                let k = j as usize * self.n + i as usize;
                if (q[0] - p[0]).hypot(q[1] - p[1]) <= r && !self.seen[k] {
                    self.seen[k] = true;
                    self.changed = true;
                    self.fit_dirty = true;
                }
            }
        }
    }
    /// the explored square's centre and side (m), with a margin: the whole of every explored cell
    /// (the fog greys whole cells, so a fit to their centres would cut the outer half of the edge
    /// cells off)
    pub fn bounds(&self, margin: f64) -> Option<([f64; 2], f64)> {
        let c = self.cell();
        let mut b: Option<[f64; 4]> = None;
        for (k, _) in self.seen.iter().enumerate().filter(|(_, s)| **s) {
            let lo = [-self.half + (k % self.n) as f64 * c, -self.half + (k / self.n) as f64 * c];
            let hi = [lo[0] + c, lo[1] + c];
            b = Some(b.map_or([lo[0], lo[1], hi[0], hi[1]], |b| [b[0].min(lo[0]), b[1].min(lo[1]), b[2].max(hi[0]), b[3].max(hi[1])]));
        }
        b.map(|b| {
            let full = 2.0 * self.half;
            let side = ((b[2] - b[0]).max(b[3] - b[1]) + 2.0 * margin).min(full);
            let lim = (self.half - side * 0.5).max(0.0);
            let cx = ((b[0] + b[2]) * 0.5).clamp(-lim, lim);
            let cy = ((b[1] + b[3]) * 0.5).clamp(-lim, lim);
            ([cx, cy], side)
        })
    }
    pub fn save(&self, p: &std::path::Path) -> anyhow::Result<()> {
        let bytes: Vec<u8> = self.seen.iter().map(|s| *s as u8).collect();
        Ok(std::fs::write(p, bytes)?)
    }
    /// a saved explored map, where it fits this one (otherwise nothing is explored)
    pub fn load(&mut self, p: &std::path::Path) {
        let b = std::fs::read(p).unwrap_or_default();
        self.seen = if b.len() == self.seen.len() { b.iter().map(|x| *x != 0).collect() } else { vec![false; self.seen.len()] };
        self.changed = true;
        self.fit_dirty = true;
    }
    /// composite big-map overlay (north up): unexplored fog for wild players + translucent
    /// kingdom territory tint & crisp ward borders on visible cells (and everywhere for observers)
    fn overlay_image(&self, grey: [u8; 4], sim: &sim::world::Sim, observer: bool) -> Image {
        let n = self.n;
        let c = self.cell();
        let has_kingdoms = !sim.kingdoms.is_empty();
        // classify every cell's controlling kingdom (base ward + skirmish border shifts) so borders
        // are drawn only between neighboring kingdoms, never along fog-of-war edges
        let mut ctrl: Vec<Option<usize>> = vec![None; n * n];
        if has_kingdoms {
            for j in 0..n {
                let y = -self.half + (j as f64 + 0.5) * c;
                let row = j * n;
                for i in 0..n {
                    let x = -self.half + (i as f64 + 0.5) * c;
                    ctrl[row + i] = sim::kingdom::controller_at(sim, [x, y]);
                }
            }
        }
        let palette = crate::ui::KINGDOM_PALETTE;
        let mut data = vec![0u8; n * n * 4];
        for j in 0..n {
            let row = j * n;
            let img_row = (n - 1 - j) * n;
            for i in 0..n {
                let k = row + i;
                let dst = (img_row + i) * 4;
                if !observer && !self.seen[k] {
                    data[dst..dst + 4].copy_from_slice(&grey);
                    continue;
                }
                if let Some(ki) = ctrl[k] {
                    let border = (i > 0 && ctrl[k - 1].is_some_and(|o| o != ki))
                        || (i + 1 < n && ctrl[k + 1].is_some_and(|o| o != ki))
                        || (j > 0 && ctrl[k - n].is_some_and(|o| o != ki))
                        || (j + 1 < n && ctrl[k + n].is_some_and(|o| o != ki));
                    let rgb = palette[ki % palette.len()];
                    let alpha = if border { 185 } else { 36 };
                    data[dst..dst + 4].copy_from_slice(&[rgb[0], rgb[1], rgb[2], alpha]);
                }
            }
        }
        Image::new(
            Extent3d { width: n as u32, height: n as u32, depth_or_array_layers: 1 },
            TextureDimension::D2,
            data,
            TextureFormat::Rgba8UnormSrgb,
            RenderAssetUsages::default(),
        )
    }
}

#[derive(Component)]
pub struct Fog;

#[derive(Component)]
pub struct Icon(usize);

#[derive(Clone, Copy)]
enum MarkerStyle {
    Badge,
    Ruler,
    Dot,
}

/// the fog/territory image over the big map, and its high-contrast marker badges, under the minimap's inset
pub fn spawn(mut commands: Commands, defs: Res<Defs>, fonts: Res<crate::ui::UiFonts>, explored: Res<Explored>, inset: Query<Entity, Added<Inset>>, mut images: ResMut<Assets<Image>>) {
    let d = &defs.play;
    let badge_fs = (defs.ui.font_size * 0.78).max(10.5) as f32;
    let n = explored.n as u32;
    for e in &inset {
        let blank = Image::new(Extent3d { width: n, height: n, depth_or_array_layers: 1 }, TextureDimension::D2, vec![0u8; (n * n * 4) as usize], TextureFormat::Rgba8UnormSrgb, RenderAssetUsages::default());
        let img = images.add(blank);
        commands.entity(e).with_children(|c| {
            c.spawn((ImageNode::new(img), Node { position_type: PositionType::Absolute, display: Display::None, ..default() }, Fog));
            for i in 0..d.icons {
                c.spawn((
                    Node {
                        position_type: PositionType::Absolute,
                        width: Val::Px(18.0),
                        height: Val::Px(18.0),
                        justify_content: JustifyContent::Center,
                        align_items: AlignItems::Center,
                        border: UiRect::all(Val::Px(1.5)),
                        border_radius: BorderRadius::MAX,
                        display: Display::None,
                        ..default()
                    },
                    BackgroundColor(Color::srgba_u8(10, 14, 22, 228)),
                    BorderColor::all(Color::WHITE),
                    ZIndex(1),
                    Icon(i),
                ))
                .with_children(|b| {
                    b.spawn((Text::new(""), fonts.font_bold(badge_fs), TextColor(Color::WHITE)));
                });
            }
        });
    }
}

/// updates the explored area and big-map fit BEFORE `minimap::follow` so opening the big map never flashes for 1 frame
pub fn update_fit(defs: Res<Defs>, play: Res<Play>, mut explored: ResMut<Explored>, mut plan: ResMut<Plan>, mut last_cell: Local<Option<[i64; 2]>>) {
    let d = &defs.play;
    let s = &play.rec.sim;
    if let Some(p) = s.player.map(|i| s.agents[i].body.p) {
        let cell = [(p[0] / d.explore_cell).floor() as i64, (p[1] / d.explore_cell).floor() as i64];
        if *last_cell != Some(cell) {
            explored.see(p, d.explore_m);
            *last_cell = Some(cell);
        }
    }
    // observers (person) see the full neighborhood cleanly on the big map without fog of war
    let observer = s.player.is_none_or(|i| s.agents[i].body.t.person);
    if explored.fit_dirty {
        plan.fit = if observer { None } else { explored.bounds(d.explore_m) };
        explored.fit_dirty = false;
    }
}

/// the fog and the high-contrast icons follow the minimap's current viewport
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn follow(
    defs: Res<Defs>,
    play: Res<Play>,
    views: Option<Res<Views>>,
    mut explored: ResMut<Explored>,
    plan: Res<Plan>,
    mut images: ResMut<Assets<Image>>,
    mut fog: Query<(&mut Node, &ImageNode), (With<Fog>, Without<Icon>)>,
    mut icons: Query<(&mut Node, &mut BackgroundColor, &mut BorderColor, &Children, &Icon), Without<Fog>>,
    mut glyphs: Query<(&mut Text, &mut TextColor)>,
    mut last_key: Local<Option<(u64, bool, [i64; 4], Option<[i64; 2]>, Option<u32>, bool)>>,
    mut last_overlay: Local<Option<(bool, u64)>>,
) {
    let d = &defs.play;
    let s = &play.rec.sim;
    let [cx, cy, k, side] = plan.shown;
    let q_shown = [(cx * 4.0).round() as i64, (cy * 4.0).round() as i64, (k * 100.0).round() as i64, side.round() as i64];
    let q_goal = play.goal.as_ref().map(|g| [(g.p[0] * 4.0).round() as i64, (g.p[1] * 4.0).round() as i64]);
    let show_markers = views.as_ref().is_some_and(|v| v.show_markers());
    let key = (s.clock.tick, plan.big, q_shown, q_goal, play.follow, show_markers);
    if !explored.changed && *last_key == Some(key) {
        return;
    }
    *last_key = Some(key);
    let at = |p: [f64; 2]| [side / 2.0 + (p[0] - cx) * k, side / 2.0 - (p[1] - cy) * k];
    let my_kingdom = s.player.and_then(|i| s.agents[i].kingdom);
    let observer = s.player.is_none_or(|i| s.agents[i].body.t.person);
    // composite territory borders + fog of war shown on the expanded big map for both wild players and observers
    let show_overlay = plan.big && (!observer || !s.kingdoms.is_empty());
    let overlay_sig = (observer, s.territory_rev);
    if show_overlay {
        let corner = at([-explored.half, explored.half]);
        let full = 2.0 * explored.half * k;
        let (fl, ft, fw) = (Val::Px(corner[0] as f32), Val::Px(corner[1] as f32), Val::Px(full as f32));
        let redraw = explored.changed || *last_overlay != Some(overlay_sig);
        for (mut n, img) in &mut fog {
            if n.display != Display::Flex {
                n.display = Display::Flex;
            }
            if n.left != fl || n.top != ft || n.width != fw || n.height != fw {
                (n.left, n.top, n.width, n.height) = (fl, ft, fw, fw);
            }
            if redraw {
                let _ = images.insert(img.image.id(), explored.overlay_image(d.fog_grey, s, observer));
            }
        }
        explored.changed = false;
        *last_overlay = Some(overlay_sig);
    } else {
        for (mut n, _) in &mut fog {
            if n.display != Display::None {
                n.display = Display::None;
            }
        }
    }
    // high-contrast markers: seats/goal/followed as dark-backed circular badges with colored rim,
    // rulers as bold star badges, and wildlife as crisp outlined kingdom-colored dots
    let col = |c: [u8; 3]| Color::srgb_u8(c[0], c[1], c[2]);
    let mut marks: Vec<(String, [f64; 2], Color, bool, MarkerStyle)> = vec![];
    if let Some(g) = &play.goal {
        marks.push((d.icon_goal.clone(), g.p, col(d.cue_dropped), true, MarkerStyle::Badge));
    }
    if let Some(a) = play.follow.and_then(|f| s.agents.iter().find(|a| a.id == f)) {
        marks.push((d.icon_follow.clone(), a.body.p, Color::srgb_u8(110, 210, 255), true, MarkerStyle::Badge));
    }
    for k in 0..s.kingdoms.len() {
        if let Some(seat) = s.kingdom_seat(k) {
            if my_kingdom == Some(k) {
                marks.push((d.icon_seat.clone(), seat, col(d.cue_seat_ally), true, MarkerStyle::Badge));
            } else if observer {
                marks.push((d.icon_seat.clone(), seat, crate::ui::kingdom_color(k), false, MarkerStyle::Badge));
            } else if explored.is_seen(seat) {
                marks.push((d.icon_rival_seat.clone(), seat, col(d.cue_seat_rival), false, MarkerStyle::Badge));
            }
        }
    }
    // active military campaign markers (Border Skirmish, Stash Raid, Defence) & quest target
    for c in &s.campaigns {
        if observer || c.player_joined || my_kingdom == Some(c.attacker) || my_kingdom == Some(c.target_kingdom) || explored.is_seen(c.objective) {
            let (icon, rgb) = match c.kind {
                sim::kingdom::CampaignKind::Skirmish => (&d.icon_skirmish, d.cue_campaign_skirmish),
                sim::kingdom::CampaignKind::Raid => (&d.icon_raid, d.cue_campaign_raid),
                sim::kingdom::CampaignKind::Defence => (&d.icon_defence, d.cue_campaign_defence),
            };
            marks.push((icon.clone(), c.objective, col(rgb), c.player_joined, MarkerStyle::Badge));
        }
    }
    if let Some(q) = &s.active_quest {
        if let Some(tp) = q.target_point {
            marks.push(("Q".into(), tp, col(d.cue_seat_ally), true, MarkerStyle::Badge));
        }
    }
    if plan.big {
        for a in s.agents.iter().filter(|a| a.present && !a.sheltered && a.den.is_some() && a.vitals.health > 0.0) {
            if !observer && !explored.is_seen(a.body.p) {
                continue;
            }
            let c = a.kingdom.map_or_else(|| col(defs.ui.text), crate::ui::kingdom_color);
            if a.rank == sim::kingdom::Rank::Ruler {
                marks.push(("^".into(), a.body.p, c, false, MarkerStyle::Ruler));
            } else {
                marks.push((String::new(), a.body.p, c, false, MarkerStyle::Dot));
            }
        }
        if let Some(v) = views.as_ref().filter(|v| v.show_markers()) {
            marks.extend(v.list.iter().map(|v| (d.icon_view.clone(), [v.target[0], v.target[1]], crate::ui::COL_MUTED, false, MarkerStyle::Badge)));
        }
    }
    let dark_bg = Color::srgba_u8(10, 14, 22, 232);
    for (mut n, mut bg, mut br, children, Icon(i)) in &mut icons {
        match marks.get(*i) {
            Some((glyph, p, colour, clamp_edge, style)) if k > 0.0 => {
                let size_px: f64 = match style {
                    MarkerStyle::Badge => 18.0,
                    MarkerStyle::Ruler => 15.0,
                    MarkerStyle::Dot => 8.0,
                };
                let half = size_px * 0.5;
                let pad = (half + 4.0).min(side * 0.45);
                let top_pad = (pad + defs.ui.font_size + 6.0).min(side * 0.45);
                let mut q = at(*p);
                if !plan.big && *clamp_edge {
                    q[0] = q[0].clamp(pad, (side - pad).max(pad));
                    q[1] = q[1].clamp(top_pad, (side - pad).max(top_pad));
                }
                let (ql, qt, qs) = (Val::Px((q[0] - half) as f32), Val::Px((q[1] - half) as f32), Val::Px(size_px as f32));
                if n.display != Display::Flex || n.left != ql || n.top != qt || n.width != qs || n.height != qs {
                    (n.display, n.left, n.top, n.width, n.height) = (Display::Flex, ql, qt, qs, qs);
                }
                let (want_bg, want_br) = match style {
                    MarkerStyle::Dot => (*colour, BorderColor::all(dark_bg)),
                    MarkerStyle::Badge | MarkerStyle::Ruler => (dark_bg, BorderColor::all(*colour)),
                };
                if bg.0 != want_bg {
                    bg.0 = want_bg;
                }
                if *br != want_br {
                    *br = want_br;
                }
                for child in children.iter() {
                    if let Ok((mut t, mut tc)) = glyphs.get_mut(child) {
                        if t.0 != *glyph {
                            t.0 = glyph.clone();
                        }
                        if tc.0 != *colour {
                            tc.0 = *colour;
                        }
                    }
                }
            }
            _ => {
                if n.display != Display::None {
                    n.display = Display::None;
                }
            }
        }
    }
}

#[derive(bevy::ecs::system::SystemParam)]
pub struct ClickUi<'w, 's> {
    windows: Query<'w, 's, &'static Window, With<PrimaryWindow>>,
    kingdom_btns: Query<'w, 's, (&'static super::overlay::KingdomActionBtn, &'static ComputedNode, &'static bevy::ui::UiGlobalTransform)>,
    kingdom_cards: Query<'w, 's, (&'static super::overlay::KingdomCard, &'static ComputedNode, &'static bevy::ui::UiGlobalTransform)>,
}

/// a click on the big map (or a kingdom card / action chip in its sidebar) sends the player there
/// or executes the clicked diplomacy/campaign/membership command
#[allow(clippy::too_many_arguments)]
pub fn click(
    mut commands: Commands,
    buttons: Res<ButtonInput<MouseButton>>,
    settings: Res<crate::ui::settings::Settings>,
    help: Option<Res<crate::ui::hud::Help>>,
    plan: Res<Plan>,
    defs: Res<Defs>,
    time: Res<Time<Real>>,
    table: Res<crate::material::Table>,
    mut meshes: ResMut<Assets<Mesh>>,
    ui: ClickUi,
    explored: Res<Explored>,
    mut view: ResMut<crate::camera::controls::View>,
    mut play: ResMut<Play>,
    mut notice: ResMut<crate::ui::hud::Notice>,
    mut sound: MessageWriter<crate::audio::Play>,
) {
    if crate::ui::modal_open(&settings, help.as_deref())
        || play.blocking_overlay()
        || !plan.big
        || plan.opened_frame
        || !buttons.just_pressed(MouseButton::Left)
    {
        return;
    }
    let Ok(w) = ui.windows.single() else { return };
    let until = time.elapsed_secs_f64() + defs.ui.notice_s;
    let flying = view.mode == crate::camera::Mode::Fly;
    let mut goto = |play: &mut Play, p: [f64; 2], min_alt: f64, fly_msg: String, walk_msg: String| {
        if flying {
            view.cam.x = p[0];
            view.cam.y = p[1];
            view.cam.ground = play.rec.sim.map.terrain.as_ref().map_or(0.0, |t| t.at(p));
            if min_alt > 0.0 {
                view.cam.z = view.cam.z.max(view.cam.ground + min_alt);
            }
            view.snapped = true;
            *notice = crate::ui::hud::Notice { text: fly_msg, until };
        } else {
            super::set_goal(&mut commands, &mut meshes, &table, &defs, play, p);
            *notice = crate::ui::hud::Notice { text: walk_msg, until };
        }
        sound.write(crate::audio::Play::ui("click"));
    };
    // clickable diplomacy / campaign / join-leave buttons inside the Living Kingdoms sidebar
    let phys = w.physical_cursor_position();
    for (super::overlay::KingdomActionBtn(slot_idx, btn_idx), node, at) in &ui.kingdom_btns {
        if node.size.y > 0.0 && crate::ui::settings::node_hovered(phys, node, at) {
            let cmd = {
                let s = &play.rec.sim;
                let order = super::overlay::ordered_kingdoms(s);
                order.get(*slot_idx).and_then(|&k| {
                    super::overlay::card_actions(s, k)
                        .into_iter()
                        .nth(*btn_idx)
                        .map(|(lbl, cmd, _)| (lbl, cmd, crate::ui::title_case(sim::kingdom::name_of(&s.layer, k))))
                })
            };
            if let Some((lbl, c, kname)) = cmd {
                play.pending.push(c);
                *notice = crate::ui::hud::Notice { text: format!("{lbl} ({kname})"), until };
                sound.write(crate::audio::Play::ui("click"));
            }
            return;
        }
    }
    // clicking a kingdom card in the Living Kingdoms sidebar sets a waypoint (or moves the sky camera) to its seat
    for (super::overlay::KingdomCard(slot_idx), node, at) in &ui.kingdom_cards {
        if node.size.y > 0.0 && crate::ui::settings::node_hovered(phys, node, at) {
            let target_seat = {
                let s = &play.rec.sim;
                let observer = s.player.is_none_or(|i| s.agents[i].body.t.person);
                let order = super::overlay::ordered_kingdoms(s);
                order.get(*slot_idx).and_then(|&k| {
                    let kname = crate::ui::title_case(sim::kingdom::name_of(&s.layer, k));
                    s.kingdom_seat(k).map(|seat| (kname, seat, observer || explored.is_seen(seat)))
                })
            };
            if let Some((kname, seat, known)) = target_seat {
                if known {
                    goto(&mut play, seat, 18.0, format!("Over {kname} seat"), format!("Walking to {kname} seat"));
                } else {
                    *notice = crate::ui::hud::Notice { text: format!("Scout {kname} first to locate its seat"), until };
                    sound.write(crate::audio::Play::ui("ui_deny"));
                }
            }
            return;
        }
    }
    let Some(c_ui) = crate::ui::minimap::cursor_in_ui(w, settings.ui_scale) else { return };
    let r = crate::ui::minimap::rect(w.width() as f64, w.height() as f64, settings.ui_scale, true, play.has_kingdoms(), &defs.ui);
    let Some(p) = crate::ui::minimap::to_map(c_ui, r, plan.shown) else { return };
    goto(&mut play, p, 0.0, "Camera moved".into(), "Waypoint set".into());
}
