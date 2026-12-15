//! The play run's HUD (GAM299, GAM300): the player's vitals as bars (health, stamina, fed, watered),
//! a dot while it carries food (with how many portions), a red flash over the window when it is
//! hurt, the paused and death screens, the action prompts with their keys, who has noticed the
//! player and what they do about it, and a feed of what happened to the player; in the world, rings
//! round what the player can use, round food lying dropped, and round a body readying to strike at
//! the player. Values in defs/render/play.toml.

use super::Play;
use crate::audio;
use crate::camera::to_bevy;
use crate::defs::Defs;
use crate::ui::hud::{border, panel, scrim, text, Help, HudVisible};
use crate::ui::minimap::Plan;
use crate::ui::settings::Settings;
use bevy::prelude::*;

#[derive(Component)]
pub struct VitalsRoot;

#[derive(Component)]
pub struct Bar(usize);

#[derive(Component)]
pub struct BarPct(usize);

#[derive(Component)]
pub struct Cargo;

#[derive(Component)]
pub struct Flash;

#[derive(Component)]
pub struct Screen;

#[derive(Component)]
pub struct Lines;

#[derive(Component)]
pub struct KingdomPanel;

/// the vitals the bars show: name and share full (hunger and thirst shown as how fed and watered)
pub fn vitals(v: &sim::mind::needs::Vitals) -> [(&'static str, f64); 4] {
    [("health", v.health), ("stamina", v.stamina), ("fed", 1.0 - v.hunger), ("watered", 1.0 - v.thirst)]
}

pub fn spawn(mut commands: Commands, defs: Res<Defs>) {
    let (u, d) = (&defs.ui, &defs.play);
    let m = Val::Px(u.margin as f32);
    let colour = |c: [u8; 3]| Color::srgb_u8(c[0], c[1], c[2]);
    // the bars, bottom centre
    let foot = Node { position_type: PositionType::Absolute, bottom: m, left: Val::Px(0.0), right: Val::Px(0.0), justify_content: JustifyContent::Center, ..default() };
    let column = Node { flex_direction: FlexDirection::Column, row_gap: Val::Px(d.bar_gap as f32), padding: UiRect::all(m), border: UiRect::all(Val::Px(u.border_px as f32)), ..default() };
    commands.spawn((foot, GlobalZIndex(crate::ui::Z_HUD), VitalsRoot)).with_children(|f| {
        f.spawn((column, BorderColor::all(border(u)), panel(u))).with_children(|c| {
            for (i, (name, _)) in vitals(&Default::default()).iter().enumerate() {
                c.spawn(Node { flex_direction: FlexDirection::Row, column_gap: Val::Px(d.bar_gap as f32), align_items: AlignItems::Center, ..default() }).with_children(|r| {
                    r.spawn((text(u, name), Node { width: Val::Px(d.bar_label_px as f32), ..default() }));
                    r.spawn((Node { width: Val::Px(d.bar_px[0] as f32), height: Val::Px(d.bar_px[1] as f32), ..default() }, BackgroundColor(colour(d.bar_back)))).with_children(|b| {
                        b.spawn((Node { width: Val::Px(d.bar_px[0] as f32), height: Val::Px(d.bar_px[1] as f32), ..default() }, BackgroundColor(colour(d.bar_colours[i])), Bar(i)));
                    });
                    r.spawn((text(u, "100%"), Node { width: Val::Px(42.0), ..default() }, BarPct(i)));
                });
            }
            c.spawn((Node { flex_direction: FlexDirection::Row, column_gap: Val::Px(d.bar_gap as f32), align_items: AlignItems::Center, display: Display::None, ..default() }, Cargo)).with_children(|r| {
                r.spawn((Node { width: Val::Px(d.cargo_px as f32), height: Val::Px(d.cargo_px as f32), border_radius: BorderRadius::MAX, ..default() }, BackgroundColor(colour(d.cargo_colour))));
                r.spawn(text(u, ""));
            });
        });
    });
    // the hurt flash and the paused / death screen over the whole window
    let whole = || Node { position_type: PositionType::Absolute, left: Val::Px(0.0), right: Val::Px(0.0), top: Val::Px(0.0), bottom: Val::Px(0.0), justify_content: JustifyContent::Center, align_items: AlignItems::Center, ..default() };
    commands.spawn((whole(), BackgroundColor(Color::NONE), GlobalZIndex(crate::ui::Z_FLASH), Flash, Pickable::IGNORE));
    commands.spawn((Node { display: Display::None, ..whole() }, scrim(), GlobalZIndex(crate::ui::Z_PLAY_MODAL), Screen)).with_children(|c| {
        c.spawn((Node { padding: UiRect::all(m), border: UiRect::all(Val::Px(u.border_px as f32)), ..default() }, BorderColor::all(border(u)), panel(u), text(u, "")));
    });
    // prompts, who has noticed and the feed, bottom right (hidden when empty)
    commands.spawn((Node { position_type: PositionType::Absolute, right: m, bottom: m, max_width: Val::Px(380.0), padding: UiRect::all(m), border: UiRect::all(Val::Px(u.border_px as f32)), display: Display::None, ..default() }, BorderColor::all(border(u)), panel(u), text(u, ""), GlobalZIndex(crate::ui::Z_HUD), Lines));
    // kingdom overview & live chronicle sidebar, shown while the big map (M) is open
    commands.spawn((Node { position_type: PositionType::Absolute, left: m, top: m, max_width: Val::Px(420.0), padding: UiRect::all(m), border: UiRect::all(Val::Px(u.border_px as f32)), display: Display::None, ..default() }, BorderColor::all(border(u)), panel(u), text(u, ""), GlobalZIndex(crate::ui::Z_BIG_MAP + 1), KingdomPanel));
}

#[allow(clippy::too_many_arguments)]
pub fn update(
    defs: Res<Defs>,
    settings: Res<Settings>,
    help: Option<Res<Help>>,
    hud_visible: Option<Res<HudVisible>>,
    plan: Option<Res<Plan>>,
    time: Res<Time<Real>>,
    mut play: ResMut<Play>,
    mut vitals_root: Query<&mut Node, (With<VitalsRoot>, Without<Bar>, Without<Cargo>, Without<Screen>, Without<Lines>)>,
    mut bars: Query<(&mut Node, &mut BackgroundColor, &Bar), (Without<VitalsRoot>, Without<Cargo>, Without<Screen>, Without<Lines>, Without<Flash>)>,
    mut pcts: Query<(&mut Text, &BarPct), Without<Lines>>,
    mut cargo: Query<(&mut Node, &Children), (With<Cargo>, Without<VitalsRoot>, Without<Bar>, Without<Screen>, Without<Lines>)>,
    mut flash: Query<&mut BackgroundColor, (With<Flash>, Without<Bar>)>,
    mut screen: Query<(&mut Node, &Children), (With<Screen>, Without<VitalsRoot>, Without<Bar>, Without<Cargo>, Without<Lines>)>,
    mut texts: Query<&mut Text, Without<BarPct>>,
    mut lines: Query<(Entity, &mut Node), (With<Lines>, Without<VitalsRoot>, Without<Bar>, Without<Cargo>, Without<Screen>)>,
    mut sound: MessageWriter<audio::Play>,
) {
    let d = &defs.play;
    let now = time.elapsed_secs_f64();
    let play = &mut *play;
    let s = &play.rec.sim;
    let Some(i) = s.player else { return };
    let a = &s.agents[i];
    let followed = play.follow.and_then(|f| s.agents.iter().find(|o| o.id == f && o.present));
    let observer = a.body.t.person && a.kingdom.is_none();
    let shown_agent = followed.unwrap_or(a);
    let hud_on = hud_visible.is_none_or(|h| h.0);
    let big = plan.as_ref().is_some_and(|p| p.big);
    let show_vitals = hud_on && !big && (!observer || followed.is_some());
    let v_disp = if show_vitals { Display::Flex } else { Display::None };
    for mut n in &mut vitals_root {
        if n.display != v_disp {
            n.display = v_disp;
        }
    }
    let v = vitals(&shown_agent.vitals);
    let pulse = (0.5 + 0.5 * (now * 6.0).sin()) as f32;
    for (mut n, mut bg, Bar(k)) in &mut bars {
        let share = v[*k].1.clamp(0.0, 1.0);
        let want_w = Val::Px((share * d.bar_px[0]) as f32);
        if n.width != want_w {
            n.width = want_w;
        }
        let base = d.bar_colours[*k];
        let want_col = if share < 0.25 {
            let mix = 0.45 * pulse;
            Color::srgb(
                (base[0] as f32 / 255.0) * (1.0 - mix) + mix,
                (base[1] as f32 / 255.0) * (1.0 - mix) + mix * 0.2,
                (base[2] as f32 / 255.0) * (1.0 - mix) + mix * 0.2,
            )
        } else {
            Color::srgb_u8(base[0], base[1], base[2])
        };
        if bg.0 != want_col {
            bg.0 = want_col;
        }
    }
    for (mut t, BarPct(k)) in &mut pcts {
        let label = format!("{:.0}%", v[*k].1.clamp(0.0, 1.0) * 100.0);
        if t.0 != label {
            t.0 = label;
        }
    }
    for (mut n, children) in &mut cargo {
        let want = if shown_agent.cargo > 0 { Display::Flex } else { Display::None };
        if n.display != want {
            n.display = want;
        }
        if shown_agent.cargo > 0 {
            let label = format!("carrying {}", shown_agent.cargo);
            for c in children.iter() {
                if let Ok(mut t) = texts.get_mut(c) {
                    if t.0 != label {
                        t.0 = label.clone();
                    }
                }
            }
        }
    }
    // hurt: flash only for active survival players (not detached observers), paired with a hurt cue
    if !observer && a.vitals.health < play.last_health {
        play.hurt_at = Some(now);
        sound.write(audio::Play::world("hurt", 0.9));
    }
    play.last_health = a.vitals.health;
    let alpha = play.hurt_at.map_or(0.0, |t| (1.0 - (now - t) / d.flash_s).max(0.0) * d.flash_alpha);
    let flash_col = Color::srgba_u8(d.flash_colour[0], d.flash_colour[1], d.flash_colour[2], (alpha * u8::MAX as f64) as u8);
    for mut b in &mut flash {
        if b.0 != flash_col {
            b.0 = flash_col;
        }
    }
    let modal = crate::ui::modal_open(&settings, help.as_deref()) || plan.is_some_and(|p| p.big);
    let dead = a.vitals.health <= 0.0;
    let says = if modal {
        None
    } else if dead {
        Some(format!(
            "YOU DIED\n{} load last save · {} settings · {} controls · Esc quit",
            settings.label("load"),
            settings.label("settings"),
            settings.label("help")
        ))
    } else if play.paused {
        Some(format!(
            "PAUSED\n{} or Esc resume · {} save · {} load\n{} controls · {} settings",
            settings.label("pause"),
            settings.label("save"),
            settings.label("load"),
            settings.label("help"),
            settings.label("settings")
        ))
    } else {
        None
    };
    for (mut n, children) in &mut screen {
        let want = if says.is_some() { Display::Flex } else { Display::None };
        if n.display != want {
            n.display = want;
        }
        let next = says.as_deref().unwrap_or("");
        for c in children.iter() {
            if let Ok(mut t) = texts.get_mut(c) {
                if t.0 != next {
                    t.0 = next.to_string();
                }
            }
        }
    }
    // the feed: drain the sim's journal so it stays bounded during long play sessions;
    // strip raw UTC date prefixes so HUD lines read cleanly and naturalistically
    let me = if a.name.is_empty() { a.body.t.kind.clone() } else { a.name.clone() };
    let my_kingdom = a.kingdom.map(|k| sim::kingdom::name_of(&s.layer, k).to_string());
    let mut fresh = Vec::new();
    for l in play.rec.sim.drain_journal() {
        if l.contains(&me) || my_kingdom.as_deref().is_some_and(|kn| l.contains(kn)) {
            // journal entries start with "YYYY-MM-DD HH:MM:SS " (20 chars)
            let clean = l.get(20..).unwrap_or(&l).to_string();
            fresh.push((now, clean));
        }
    }
    play.feed.extend(fresh);
    play.feed.retain(|(t, _)| now - *t < d.feed_s);
    let keep = play.feed.len().saturating_sub(d.feed_lines);
    play.feed.drain(..keep);
    let s = &play.rec.sim;
    let a = &s.agents[i];
    let mut out: Vec<String> = sim::act::actions(s, i).into_iter().map(|(slot, _, hint)| format!("[{}] {hint}", settings.label(slot))).collect();
    // naturalistic nose/track impression for wild animal players
    if let Some(scent) = sim::kingdom::scent_impression(s, i) {
        out.push(scent);
    }
    // who has noticed the player: species-grounded unspoken body-language impressions (skip for
    // detached observers and cap to the 3 nearest notices so crowds never flood the HUD)
    if !observer {
        let mut noticed: Vec<(f64, usize)> = s
            .agents
            .iter()
            .enumerate()
            .filter(|(_, o)| o.present && !o.sheltered && o.id != a.id && o.mind.aware.get(&a.id).is_some_and(|w| *w >= d.noticed))
            .map(|(j, o)| ((o.body.p[0] - a.body.p[0]).hypot(o.body.p[1] - a.body.p[1]), j))
            .collect();
        noticed.sort_by(|x, y| x.0.total_cmp(&y.0));
        for (_, j) in noticed.into_iter().take(3) {
            out.push(sim::kingdom::impression(s, j, i));
        }
    }
    if a.kingdom.is_none() && !s.chronicle.is_empty() {
        let start = s.chronicle.len().saturating_sub(d.feed_lines);
        for e in &s.chronicle[start..] {
            out.push(format!("{} {}", e.local, e.text));
        }
    } else {
        out.extend(play.feed.iter().map(|(_, l)| l.clone()));
    }
    let joined = out.join("\n");
    let want_disp = if !hud_on || big || out.is_empty() { Display::None } else { Display::Flex };
    for (e, mut n) in &mut lines {
        if n.display != want_disp {
            n.display = want_disp;
        }
        if let Ok(mut t) = texts.get_mut(e) {
            if t.0 != joined {
                t.0 = joined.clone();
            }
        }
    }
}

/// big-map kingdom overview & live chronicle sidebar (observer field notes, no bureaucratic menus)
pub fn kingdom_panel(
    settings: Res<Settings>,
    help: Option<Res<Help>>,
    plan: Option<Res<Plan>>,
    play: Res<Play>,
    mut panel: Query<(&mut Node, &mut Text), With<KingdomPanel>>,
    mut last: Local<Option<(u64, bool)>>,
) {
    let s = &play.rec.sim;
    let show = plan.is_some_and(|p| p.big) && !crate::ui::modal_open(&settings, help.as_deref()) && !play.blocking_overlay() && !s.kingdoms.is_empty();
    let key = (s.clock.tick, show);
    if *last == Some(key) {
        return;
    }
    *last = Some(key);
    let disp = if show { Display::Flex } else { Display::None };
    let text = if show {
        let my_k = s.player.and_then(|i| s.agents[i].kingdom);
        let mut rows: Vec<String> = vec!["NEIGHBORHOOD BANDS".into()];
        let mut order: Vec<usize> = (0..s.kingdoms.len()).filter(|&k| s.layer.kingdoms[k].members > 0).collect();
        order.sort_by_key(|&k| sim::kingdom::rank_of(s, k));
        for k in order {
            let kg = &s.layer.kingdoms[k];
            let st = &s.kingdoms[k];
            let active = s
                .agents
                .iter()
                .enumerate()
                .filter(|(idx, x)| x.kingdom == Some(k) && x.den.is_some() && x.present && !sim::kingdom::is_asleep(s, *idx) && x.vitals.health > 0.0)
                .count();
            let ruler = sim::kingdom::ruler_of(s, k).map_or_else(|| "unled".into(), |r| format!("led by {} ({})", r.name, r.body.t.kind.replace('_', " ")));
            let marks = sim::kingdom::active_marks_of(s, k);
            let cont = sim::kingdom::seat_contested(s, k).map(|rk| format!(" | CONTESTED by {}", sim::kingdom::name_of(&s.layer, rk))).unwrap_or_default();
            let you = if my_k == Some(k) { " [you]" } else { "" };
            rows.push(format!("{}{you} - {ruler}\n   {active}/{} active | cache {} | {marks} marks{cont}", kg.name, kg.members, st.stash));
        }
        if !s.chronicle.is_empty() {
            rows.push("\nCHRONICLE".into());
            let start = s.chronicle.len().saturating_sub(8);
            for e in s.chronicle[start..].iter().rev() {
                rows.push(format!("- {} {}", e.local, e.text));
            }
        }
        rows.join("\n")
    } else {
        String::new()
    };
    for (mut n, mut t) in &mut panel {
        if n.display != disp {
            n.display = disp;
        }
        if show && t.0 != text {
            t.0 = text.clone();
        }
    }
}

/// rings in the world: what the player can use within reach, food lying dropped, a body readying
/// to strike at the player
pub fn cues(play: Res<Play>, defs: Res<Defs>, mut gizmos: Gizmos) {
    let d = &defs.play;
    let s = &play.rec.sim;
    let Some(i) = s.player else { return };
    let me = &s.agents[i];
    let ground = |p: [f64; 2]| s.map.terrain.as_ref().map_or(0.0, |t| t.at(p));
    let flat = Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2);
    let ring = |g: &mut Gizmos, p: [f64; 2], z: f64, r: f64, c: [u8; 3]| {
        g.circle(Isometry3d::new(to_bevy([p[0], p[1], z + d.cue_lift]), flat), r as f32, Color::srgb_u8(c[0], c[1], c[2]));
    };
    let reach2 = d.cue_reach * d.cue_reach;
    let smell2 = me.body.t.smell * me.body.t.smell;
    let mark_reach = me.body.t.smell.max(d.mark_reach);
    let mark_reach2 = mark_reach * mark_reach;
    let seat_reach2 = d.seat_reach * d.seat_reach;
    let act_things = &sim::act::def().thing;
    let mut smelled_food: Vec<(f64, [f64; 2], f64)> = vec![];
    for t in &s.things {
        if t.indoor != me.body.indoor {
            continue;
        }
        let dx = t.p[0] - me.body.p[0];
        let dy = t.p[1] - me.body.p[1];
        let d2 = dx * dx + dy * dy;
        if t.tipped && t.food > 0 {
            ring(&mut gizmos, t.p, t.z.max(ground(t.p)), d.cue_ring, d.cue_dropped);
        } else if (t.food > 0 || t.tipped) && d2 <= reach2 {
            ring(&mut gizmos, t.p, t.z.max(ground(t.p)), d.cue_ring, d.cue_use);
        } else if t.food > 0 && smell2 > 0.0 && d2 <= smell2 {
            if let Some(td) = act_things.get(&t.kind) {
                if !td.food.is_empty()
                    && me.body.t.diet.iter().any(|x| x == &td.food)
                    && sim::senses::Senses::smells(&me.body.t, me.body.p, t.p, t.lid > 0 && !t.tipped)
                {
                    smelled_food.push((d2, t.p, t.z.max(ground(t.p))));
                }
            }
        }
    }
    if smelled_food.len() > d.scent_food_max {
        smelled_food.select_nth_unstable_by(d.scent_food_max, |a, b| a.0.total_cmp(&b.0));
        smelled_food.truncate(d.scent_food_max);
    }
    for (_, p, z) in smelled_food {
        ring(&mut gizmos, p, z, d.cue_ring * 0.85, d.cue_scent_food);
    }
    for dr in &s.drops {
        if dr.buried {
            if me.body.t.smell > 0.0 && sim::senses::Senses::smells(&me.body.t, me.body.p, dr.p, dr.muffled_for(me.kingdom)) {
                ring(&mut gizmos, dr.p, dr.z.max(ground(dr.p)), d.cue_ring * 0.9, d.cue_buried);
            }
        } else {
            ring(&mut gizmos, dr.p, dr.z.max(ground(dr.p)), d.cue_ring, d.cue_dropped);
        }
    }
    let now = s.now();
    for m in &s.marks {
        let dx = m.p[0] - me.body.p[0];
        let dy = m.p[1] - me.body.p[1];
        if dx * dx + dy * dy > mark_reach2 {
            continue;
        }
        let strength = m.strength(now);
        if strength <= 0.0 {
            continue;
        }
        let colour = if me.kingdom == Some(m.kingdom) { d.cue_mark_ally } else { d.cue_mark_rival };
        ring(&mut gizmos, m.p, ground(m.p), d.mark_ring * strength, colour);
    }
    for k in 0..s.kingdoms.len() {
        let Some(seat) = sim::kingdom::seat_of(&s.layer, k) else { continue };
        let dx = seat[0] - me.body.p[0];
        let dy = seat[1] - me.body.p[1];
        if dx * dx + dy * dy > seat_reach2 {
            continue;
        }
        let is_mine = me.kingdom == Some(k);
        let contested = sim::kingdom::seat_contested(s, k).is_some();
        if !is_mine && !contested && s.kingdoms[k].stash == 0 {
            continue;
        }
        let colour = if contested {
            d.cue_seat_contested
        } else if is_mine {
            d.cue_seat_ally
        } else {
            d.cue_seat_rival
        };
        let z = ground(seat);
        ring(&mut gizmos, seat, z, d.seat_ring, colour);
        if contested {
            ring(&mut gizmos, seat, z, d.seat_ring * 1.35, colour);
        }
    }
    // subtle directional paw-track traces so the neighborhood carries living signs of recent passage
    for tr in &s.tracks {
        let dx = tr.p[0] - me.body.p[0];
        let dy = tr.p[1] - me.body.p[1];
        if dx * dx + dy * dy > mark_reach2 {
            continue;
        }
        let strength = tr.strength(now);
        if strength <= 0.05 {
            continue;
        }
        let z = ground(tr.p) + d.cue_lift * 0.7;
        let len = 0.22 * strength;
        let (fx, fy) = (tr.yaw.cos() * len, tr.yaw.sin() * len);
        let a = to_bevy([tr.p[0] - fx, tr.p[1] - fy, z]);
        let b = to_bevy([tr.p[0] + fx, tr.p[1] + fy, z]);
        let col = if me.kingdom.is_some() && me.kingdom == tr.kingdom { d.cue_mark_ally } else { d.cue_buried };
        gizmos.line(a, b, Color::srgba_u8(col[0], col[1], col[2], (strength * 180.0) as u8));
    }
    for o in s.agents.iter().filter(|o| o.present && !o.sheltered && o.id != me.id) {
        if let Some(r) = o.mind.react.as_ref().filter(|r| r.at == me.id) {
            let colour = if d.strike_does.contains(&r.does) {
                Some(d.cue_strike)
            } else if r.does == "warn" {
                Some(d.cue_dropped)
            } else if r.does == "greet" {
                Some(d.cue_mark_ally)
            } else {
                None
            };
            if let Some(c) = colour {
                ring(&mut gizmos, o.body.p, o.body.z, o.body.t.radius + d.cue_ring, c);
            }
        }
    }
}
