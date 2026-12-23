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
            let side = ((b[2] - b[0]).max(b[3] - b[1]) + 2.0 * margin).max(160.0).min(full);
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
    pub fn load(&mut self, p: &std::path::Path) {
        let b = std::fs::read(p).unwrap_or_default();
        self.seen = if b.len() == self.seen.len() { b.iter().map(|x| *x != 0).collect() } else { vec![false; self.seen.len()] };
        self.changed = true;
        self.fit_dirty = true;
    }
    fn overlay_image(&self, grey: [u8; 4], sim: &sim::world::Sim, observer: bool) -> Image {
        let n = self.n;
        let w = n * 2;
        let sub_c = self.cell() * 0.5;
        let has_kingdoms = !sim.kingdoms.is_empty();
        let viewer = if observer { None } else { sim.player };
        let mut ctrl: Vec<Option<usize>> = vec![None; w * w];
        if has_kingdoms {
            for j in 0..w {
                let y = -self.half + (j as f64 + 0.5) * sub_c;
                let row = j * w;
                for i in 0..w {
                    let x = -self.half + (i as f64 + 0.5) * sub_c;
                    ctrl[row + i] = sim::kingdom::controller_at(sim, [x, y])
                        .filter(|&ki| sim.awareness_of_kingdom(viewer, ki) != sim::Awareness::Unknown);
                }
            }
        }
        let seen_at = |x: f64, y: f64| -> f32 {
            let fx = (x + self.half) / self.cell() - 0.5;
            let fy = (y + self.half) / self.cell() - 0.5;
            let i0 = fx.floor() as i64;
            let j0 = fy.floor() as i64;
            let tx = (fx - i0 as f64).clamp(0.0, 1.0) as f32;
            let ty = (fy - j0 as f64).clamp(0.0, 1.0) as f32;
            let s = |ii: i64, jj: i64| -> f32 {
                if ii >= 0 && jj >= 0 && (ii as usize) < n && (jj as usize) < n && self.seen[jj as usize * n + ii as usize] {
                    1.0
                } else {
                    0.0
                }
            };
            let a = s(i0, j0) * (1.0 - tx) + s(i0 + 1, j0) * tx;
            let b = s(i0, j0 + 1) * (1.0 - tx) + s(i0 + 1, j0 + 1) * tx;
            a * (1.0 - ty) + b * ty
        };
        let palette = crate::ui::KINGDOM_PALETTE;
        let mut data = vec![0u8; w * w * 4];
        for j in 0..w {
            let y = -self.half + (j as f64 + 0.5) * sub_c;
            let row = j * w;
            let img_row = (w - 1 - j) * w;
            for i in 0..w {
                let x = -self.half + (i as f64 + 0.5) * sub_c;
                let k = row + i;
                let dst = (img_row + i) * 4;
                let vis = if observer { 1.0 } else { seen_at(x, y) };
                if vis < 0.99 {
                    let fog_a = ((1.0 - vis) * grey[3] as f32).round().clamp(0.0, 255.0) as u8;
                    if vis <= 0.05 {
                        data[dst..dst + 4].copy_from_slice(&[grey[0], grey[1], grey[2], fog_a]);
                        continue;
                    }
                    if let Some(ki) = ctrl[k] {
                        let rgb = palette[ki % palette.len()];
                        let tint = (30.0 * vis) as f32;
                        let fa = fog_a as f32;
                        let out_a = (fa + tint).min(255.0);
                        let mix = if out_a > 0.0 { tint / out_a } else { 0.0 };
                        let r = (grey[0] as f32 * (1.0 - mix) + rgb[0] as f32 * mix) as u8;
                        let g = (grey[1] as f32 * (1.0 - mix) + rgb[1] as f32 * mix) as u8;
                        let b = (grey[2] as f32 * (1.0 - mix) + rgb[2] as f32 * mix) as u8;
                        data[dst..dst + 4].copy_from_slice(&[r, g, b, out_a as u8]);
                    } else {
                        data[dst..dst + 4].copy_from_slice(&[grey[0], grey[1], grey[2], fog_a]);
                    }
                    continue;
                }
                if let Some(ki) = ctrl[k] {
                    let border = (i > 0 && ctrl[k - 1] != Some(ki))
                        || (i + 1 < w && ctrl[k + 1] != Some(ki))
                        || (j > 0 && ctrl[k - w] != Some(ki))
                        || (j + 1 < w && ctrl[k + w] != Some(ki));
                    let rgb = palette[ki % palette.len()];
                    let alpha = if border { 196 } else { 30 };
                    data[dst..dst + 4].copy_from_slice(&[rgb[0], rgb[1], rgb[2], alpha]);
                }
            }
        }
        Image::new(
            Extent3d { width: w as u32, height: w as u32, depth_or_array_layers: 1 },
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
    HollowRing,
}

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

pub fn update_fit(
    defs: Res<Defs>,
    play: Res<Play>,
    world_gen: Res<crate::WorldGen>,
    mut explored: ResMut<Explored>,
    mut plan: ResMut<Plan>,
    mut seen_gen: Local<u64>,
    mut last_cell: Local<Option<[i64; 2]>>,
) {
    if *seen_gen != world_gen.0 {
        *seen_gen = world_gen.0;
        *last_cell = None;
    }
    let d = &defs.play;
    let s = &play.rec.sim;
    if let Some(p) = s.player.map(|i| s.agents[i].body.p) {
        let cell = [(p[0] / d.explore_cell).floor() as i64, (p[1] / d.explore_cell).floor() as i64];
        if *last_cell != Some(cell) {
            explored.see(p, d.explore_m);
            *last_cell = Some(cell);
        }
    }
    let observer = s.player.is_none_or(|i| s.agents[i].body.t.person);
    if explored.fit_dirty {
        plan.fit = if observer { None } else { explored.bounds(d.explore_m) };
        explored.fit_dirty = false;
    }
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn follow(
    defs: Res<Defs>,
    play: Res<Play>,
    views: Option<Res<Views>>,
    mut explored: ResMut<Explored>,
    plan: Res<Plan>,
    mut images: ResMut<Assets<Image>>,
    mut fog: Query<(&mut Node, &mut ImageNode), (With<Fog>, Without<Icon>)>,
    mut icons: Query<(&mut Node, &mut BackgroundColor, &mut BorderColor, &Children, &Icon), Without<Fog>>,
    mut glyphs: Query<(&mut Text, &mut TextColor)>,
    world_gen: Res<crate::WorldGen>,
    mut seen_gen: Local<u64>,
    mut last_key: Local<Option<(u64, bool, [i64; 4], bool, usize, usize, Option<(u32, u32)>)>>,
    mut last_overlay: Local<Option<(bool, u64, usize)>>,
) {
    if *seen_gen != world_gen.0 {
        *seen_gen = world_gen.0;
        *last_key = None;
        *last_overlay = None;
    }
    let d = &defs.play;
    let s = &play.rec.sim;
    let [cx, cy, k, side] = plan.shown;
    let q_shown = [(cx * 4.0).round() as i64, (cy * 4.0).round() as i64, (k * 100.0).round() as i64, side.round() as i64];
    let show_markers = views.as_ref().is_some_and(|v| v.show_markers());
    let quest_key = s.active_quest.as_ref().map(|q| (q.giver_id, q.progress));
    let key = (
        s.clock.tick,
        plan.big,
        q_shown,
        show_markers,
        s.discovered_dens.len(),
        s.discovered_kingdoms.len(),
        quest_key,
    );
    if !explored.changed && *last_key == Some(key) {
        return;
    }
    *last_key = Some(key);
    let at = |p: [f64; 2]| [side / 2.0 + (p[0] - cx) * k, side / 2.0 - (p[1] - cy) * k];
    let my_kingdom = s.player.and_then(|i| s.agents[i].kingdom);
    let observer = s.player.is_none_or(|i| s.agents[i].body.t.person);
    let show_overlay = !observer || !s.kingdoms.is_empty();
    let overlay_sig = (observer, s.territory_rev, s.discovered_kingdoms.len());
    if show_overlay {
        let redraw = explored.changed || *last_overlay != Some(overlay_sig);
        let tex_w = (explored.n * 2) as f64;
        let full_w = 2.0 * explored.half;
        let (fl, ft, fw, rad, rect) = if plan.big {
            let corner = at([-explored.half, explored.half]);
            let full = full_w * k;
            (Val::Px(corner[0] as f32), Val::Px(corner[1] as f32), Val::Px(full as f32), BorderRadius::ZERO, None)
        } else {
            let half_shown = side / (2.0 * k.max(1e-6));
            let to_tex_x = |wx: f64| ((wx + explored.half) / full_w) * tex_w;
            let to_tex_y = |wy: f64| ((explored.half - wy) / full_w) * tex_w;
            let x0 = to_tex_x(cx - half_shown).clamp(0.0, (tex_w - 1.0).max(0.0));
            let y0 = to_tex_y(cy + half_shown).clamp(0.0, (tex_w - 1.0).max(0.0));
            let x1 = to_tex_x(cx + half_shown).clamp(x0 + 1.0, tex_w.max(x0 + 1.0));
            let y1 = to_tex_y(cy - half_shown).clamp(y0 + 1.0, tex_w.max(y0 + 1.0));
            (Val::Px(0.0), Val::Px(0.0), Val::Px(side as f32), BorderRadius::MAX, Some(Rect::new(x0 as f32, y0 as f32, x1 as f32, y1 as f32)))
        };
        for (mut n, mut img) in &mut fog {
            if n.display != Display::Flex {
                n.display = Display::Flex;
            }
            if n.left != fl || n.top != ft || n.width != fw || n.height != fw || n.border_radius != rad {
                (n.left, n.top, n.width, n.height, n.border_radius) = (fl, ft, fw, fw, rad);
            }
            if img.rect != rect {
                img.rect = rect;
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
    let col = |c: [u8; 3]| Color::srgb_u8(c[0], c[1], c[2]);
    let mut marks: Vec<(String, [f64; 2], Color, bool, MarkerStyle)> = vec![];
    let home_den = s.player.and_then(|pi| s.player_home_den.or(s.agents[pi].den));
    if let Some(di) = home_den {
        if let Some(spot) = s.den_spot(di) {
            marks.push((String::new(), spot, Color::srgb_u8(102, 208, 138), false, MarkerStyle::HollowRing));
        }
    }
    let viewer = if observer { None } else { s.player };
    let mini_half = side / (2.0 * k.max(1e-4)) + 4.0;
    for di in 0..s.layer.dens.len() {
        if Some(di) == home_den {
            continue;
        }
        let vacant = sim::kingdom::is_vacant_den(s, di);
        if !plan.big && vacant {
            continue;
        }
        let show_den = if observer {
            plan.big && vacant
        } else {
            s.awareness_of_den(viewer, di) != sim::Awareness::Unknown
        };
        if !show_den {
            continue;
        }
        let spot = s.den_spot(di).unwrap_or(s.layer.dens[di].p);
        if !plan.big && ((spot[0] - cx).abs() > mini_half || (spot[1] - cy).abs() > mini_half) {
            continue;
        }
        let den_col = if vacant {
            Color::srgb_u8(228, 174, 102)
        } else {
            let known_k = sim::kingdom::den_owner(s, di)
                .filter(|&dk| s.awareness_of_kingdom(viewer, dk) != sim::Awareness::Unknown);
            known_k.map_or_else(|| Color::srgb_u8(168, 178, 194), crate::ui::kingdom_color)
        };
        marks.push((String::new(), spot, den_col, false, MarkerStyle::HollowRing));
    }
    for (ci, c) in s.campaigns.iter().enumerate() {
        if s.awareness_of_party(viewer, ci) != sim::Awareness::InSight {
            continue;
        }
        let marker_p = if c.player_joined {
            s.player.and_then(|pi| sim::kingdom::campaign_target_for(s, pi)).unwrap_or(c.objective)
        } else {
            c.objective
        };
        if !plan.big && ((marker_p[0] - cx).abs() > mini_half || (marker_p[1] - cy).abs() > mini_half) {
            continue;
        }
        let rgb = match c.kind {
            sim::kingdom::CampaignKind::Skirmish => d.cue_campaign_skirmish,
            sim::kingdom::CampaignKind::Raid => d.cue_campaign_raid,
            sim::kingdom::CampaignKind::Defence => d.cue_campaign_defence,
        };
        marks.push((String::new(), marker_p, col(rgb), false, MarkerStyle::Badge));
    }
    for (ai, a) in s.agents.iter().enumerate() {
        if a.den.is_none() || Some(ai) == s.player || s.awareness_of_agent(viewer, ai) != sim::Awareness::InSight {
            continue;
        }
        if !plan.big && ((a.body.p[0] - cx).abs() > mini_half || (a.body.p[1] - cy).abs() > mini_half) {
            continue;
        }
        let known_k = a.kingdom.filter(|&k| s.awareness_of_kingdom(viewer, k) != sim::Awareness::Unknown);
        let c = known_k.map_or_else(|| col(defs.ui.text), crate::ui::kingdom_color);
        if known_k.is_some() && a.rank == sim::kingdom::Rank::Ruler {
            marks.push((String::new(), a.body.p, c, false, MarkerStyle::Ruler));
        } else {
            marks.push((String::new(), a.body.p, c, false, MarkerStyle::Dot));
        }
    }
    if let Some(q) = &s.active_quest {
        let live_pt = q
            .target_agent
            .and_then(|tid| s.agents.iter().find(|a| a.id == tid && a.present && !a.sheltered).map(|a| a.body.p))
            .or(q.target_point);
        if let Some(tp) = live_pt {
            marks.push(("Q".into(), tp, Color::srgb_u8(255, 214, 72), false, MarkerStyle::Badge));
        }
    }
    if plan.big {
        for k in 0..s.kingdoms.len() {
            if s.awareness_of_kingdom(viewer, k) == sim::Awareness::Unknown {
                continue;
            }
            if let Some(seat) = s.kingdom_den(k) {
                if my_kingdom == Some(k) {
                    marks.push((String::new(), seat, col(d.cue_den_ally), false, MarkerStyle::Badge));
                } else if observer {
                    marks.push((String::new(), seat, crate::ui::kingdom_color(k), false, MarkerStyle::Badge));
                } else {
                    let hostile = my_kingdom.is_some() || sim::kingdom::is_exiled(s, k);
                    let c = if hostile { col(d.cue_den_rival) } else { crate::ui::kingdom_color(k) };
                    marks.push((String::new(), seat, c, false, MarkerStyle::Badge));
                }
            }
        }
        if let Some(pi) = s.player.filter(|&pi| sim::kingdom::can_command_party(s, pi)) {
            if let Some(c) = sim::kingdom::active_for_agent(s, s.agents[pi].id) {
                let hp = c.heavy_order.order_point;
                let ap = c.agile_order.order_point;
                if (hp[0] - ap[0]).hypot(hp[1] - ap[1]) <= 0.6 {
                    marks.push((String::new(), hp, Color::srgb_u8(116, 184, 248), false, MarkerStyle::Badge));
                } else {
                    marks.push((String::new(), hp, Color::srgb_u8(242, 186, 82), false, MarkerStyle::Badge));
                    marks.push((String::new(), ap, Color::srgb_u8(110, 210, 255), false, MarkerStyle::Badge));
                }
            }
        }
        if let Some(v) = views.as_ref().filter(|v| v.show_markers()) {
            marks.extend(v.list.iter().map(|v| (String::new(), [v.target[0], v.target[1]], crate::ui::COL_MUTED, false, MarkerStyle::Dot)));
        }
    }
    let dark_bg = Color::srgba_u8(10, 14, 22, 232);
    for (mut n, mut bg, mut br, children, Icon(i)) in &mut icons {
        match marks.get(*i) {
            Some((glyph, p, colour, clamp_edge, style)) if k > 0.0 => {
                let size_px: f64 = match style {
                    MarkerStyle::Badge => 13.0,
                    MarkerStyle::Ruler => 11.0,
                    MarkerStyle::HollowRing => 10.0,
                    MarkerStyle::Dot => 7.0,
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
                    MarkerStyle::HollowRing => (Color::srgba_u8(10, 14, 22, 92), BorderColor::all(*colour)),
                    MarkerStyle::Ruler => (*colour, BorderColor::all(Color::srgb_u8(245, 224, 138))),
                    MarkerStyle::Badge => (colour.with_alpha(0.32), BorderColor::all(*colour)),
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
    script: Option<Res<'w, crate::script::Script>>,
    viewport: Option<Res<'w, crate::ui::ViewportSize>>,
    kingdom_btns: Query<'w, 's, (&'static super::overlay::KingdomActionBtn, &'static ComputedNode, &'static bevy::ui::UiGlobalTransform)>,
}

#[allow(clippy::too_many_arguments)]
pub fn click(
    buttons: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
    settings: Res<crate::ui::settings::Settings>,
    help: Option<Res<crate::ui::hud::Help>>,
    plan: Res<Plan>,
    defs: Res<Defs>,
    time: Res<Time<Real>>,
    ui: ClickUi,
    mut play: ResMut<Play>,
    mut notice: ResMut<crate::ui::hud::Notice>,
    mut sound: MessageWriter<crate::audio::Play>,
) {
    let left = buttons.just_pressed(MouseButton::Left);
    let right = buttons.just_pressed(MouseButton::Right);
    if crate::ui::modal_open(&settings, help.as_deref())
        || play.blocking_overlay()
        || !plan.big
        || plan.opened_frame
        || (!left && !right)
    {
        return;
    }
    let now = time.elapsed_secs_f64();
    let until = now + defs.ui.notice_s;
    let shift = keys.pressed(KeyCode::ShiftLeft) || keys.pressed(KeyCode::ShiftRight);
    let band_order_click = play.can_command_party() && (right || (left && shift));
    let phys = ui
        .windows
        .single()
        .ok()
        .and_then(|w| w.physical_cursor_position())
        .or_else(|| ui.script.as_deref().and_then(|s| s.ipc_cursor));
    if phys.is_none() {
        return;
    }
    if left && !shift {
        for (super::overlay::KingdomActionBtn(slot_idx, btn_idx), node, at) in &ui.kingdom_btns {
            if node.size.y > 0.0 && crate::ui::settings::node_hovered(phys, node, at) {
                let cmd = {
                    let s = &play.rec.sim;
                    let order = super::overlay::ordered_known_kingdoms(s);
                    order.get(*slot_idx).and_then(|&k| {
                        super::overlay::card_actions(s, k)
                            .into_iter()
                            .nth(*btn_idx)
                            .map(|(lbl, cmd, _)| (lbl, cmd, crate::ui::title_case(sim::kingdom::name_of(&s.layer, k))))
                    })
                };
                if let Some((lbl, c, kname)) = cmd {
                    let cue = match &c {
                        sim::act::Command::JoinKingdom(_)
                        | sim::act::Command::JoinCampaign(_)
                        | sim::act::Command::StartCampaign { .. } => "kingdom",
                        _ => "click",
                    };
                    play.pending.push(c);
                    *notice = crate::ui::hud::Notice::ok(format!("{lbl} ({kname})"), until);
                    sound.write(crate::audio::Play::ui(cue));
                }
                return;
            }
        }
    }
    if !band_order_click {
        return;
    }
    let (c_ui, ww, wh) = if let Ok(w) = ui.windows.single() {
        let Some(c_ui) = crate::ui::minimap::cursor_in_ui(w, settings.ui_scale) else { return };
        (c_ui, w.width() as f64, w.height() as f64)
    } else if let Some(p) = phys {
        let vp = ui.viewport.as_deref().map_or(Vec2::new(1280.0, 720.0), |v| v.0);
        let sc = settings.ui_scale.max(0.5);
        ([p.x as f64 / sc, p.y as f64 / sc], vp.x as f64, vp.y as f64)
    } else {
        return;
    };
    let r = crate::ui::minimap::rect(ww, wh, settings.ui_scale, true, play.has_sidebar(), &defs.ui);
    let Some(p) = crate::ui::minimap::to_map(c_ui, r, plan.shown) else { return };
    let grp = play.party_group;
    let toast = format!("{}: Move to marked map point", grp.label());
    super::issue_band_order(
        &mut play,
        sim::act::Command::PartyMove { group: grp, order: sim::kingdom::MoveOrder::MoveTo(p) },
        Some(p),
        "move:0",
        toast,
        now,
        defs.ui.notice_s,
        &mut notice,
        &mut sound,
    );
}
