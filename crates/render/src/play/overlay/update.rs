use super::*;

#[derive(bevy::ecs::system::SystemParam)]
pub struct OverlayCtx<'w, 's> {
    defs: Res<'w, Defs>,
    settings: Res<'w, Settings>,
    help: Option<Res<'w, Help>>,
    hud_visible: Option<Res<'w, HudVisible>>,
    plan: Option<Res<'w, Plan>>,
    fonts: Res<'w, UiFonts>,
    time: Res<'w, Time<Real>>,
    handles: Res<'w, OverlayHandles>,
    viewport: Option<Res<'w, ViewportSize>>,
    walls: Option<Res<'w, crate::camera::controls::Walls>>,
    windows: Query<'w, 's, &'static Window>,
    cam_q: Query<'w, 's, (&'static Camera, &'static GlobalTransform), (With<Camera3d>, Without<crate::ui::minimap::PlanCamera>)>,
    row_geo: Query<'w, 's, (&'static ComputedNode, &'static UiGlobalTransform)>,
}

#[derive(Default)]
pub struct OverlayCache {
    seen_gen: u64,
    last_shown_id: Option<u32>,
    last_action_slots: Vec<(String, Color, Option<[f64; 3]>)>,
    last_pause_sig: Option<(bool, bool, usize, bool, u64)>,
    last_tactical_sig: Option<(u64, sim::kingdom::PartyGroup, bool)>,
    noticed: std::collections::HashMap<u32, (String, f64)>,
}

const LOOK_ARC_S: f64 = 3.0;

pub fn stack_action_rows(raw: &[[f32; 2]], min_dx: f32, row_h: f32, min_y: f32, max_y: f32) -> Vec<[f32; 2]> {
    let mut placed: Vec<[f32; 2]> = Vec::with_capacity(raw.len());
    for &p in raw {
        let mut q = [p[0], p[1].clamp(min_y, max_y)];
        for _ in 0..raw.len().saturating_add(2) {
            if let Some(hit) = placed
                .iter()
                .find(|prev| (q[0] - prev[0]).abs() < min_dx && (q[1] - prev[1]).abs() < row_h)
            {
                let next_y = hit[1] + row_h;
                if next_y <= max_y {
                    q[1] = next_y;
                } else {
                    q[1] = (hit[1] - row_h).max(min_y);
                    break;
                }
            } else {
                break;
            }
        }
        placed.push(q);
    }
    placed
}

#[allow(clippy::too_many_arguments)]
pub fn update(
    ctx: OverlayCtx,
    mut view: ResMut<crate::camera::controls::View>,
    mut play: ResMut<Play>,
    mut nodes: Query<&mut Node>,
    mut texts: Query<&mut Text>,
    mut text_colors: Query<&mut TextColor>,
    mut bgs: Query<&mut BackgroundColor>,
    mut borders: Query<&mut BorderColor>,
    mut img_nodes: Query<&mut ImageNode>,
    mut transforms: Query<&mut UiTransform>,
    mut sound: MessageWriter<audio::Play>,
    mut notice: ResMut<crate::ui::hud::Notice>,
    world_gen: Res<crate::WorldGen>,
    mut cache: Local<OverlayCache>,
    mut last_danger_at: Local<f64>,
) {
    if cache.seen_gen != world_gen.0 {
        *cache = OverlayCache { seen_gen: world_gen.0, ..default() };
    }
    let OverlayCache {
        ref mut last_shown_id,
        ref mut last_action_slots,
        ref mut last_pause_sig,
        ref mut last_tactical_sig,
        ref mut noticed,
        ..
    } = *cache;
    let defs = &ctx.defs;
    let settings = &ctx.settings;
    let help = ctx.help.as_deref();
    let hud_visible = ctx.hud_visible.as_deref();
    let plan = ctx.plan.as_deref();
    let handles = &ctx.handles;
    let windows = &ctx.windows;
    let row_geo = &ctx.row_geo;
    let d = &defs.play;
    let now = ctx.time.elapsed_secs_f64();
    let dt = ctx.time.delta_secs_f64().min(0.1);
    let play = &mut *play;
    let suppressed = hud_suppressed(hud_visible, settings, help, plan, Some(play));
    let modal = crate::ui::modal_open(settings, help) || plan.is_some_and(|p| p.big);
    let Some(i) = play.rec.sim.player else { return };
    let a = &play.rec.sim.agents[i];
    let observer = a.body.t.person && a.kingdom.is_none();
    let shown_agent = a;
    let dead = a.vitals.health <= 0.0;
    let show_screen = !modal && (dead || play.paused);

    let cursor = windows.iter().next().and_then(|w| w.physical_cursor_position());
    set_disp(&mut nodes, handles.screen, if show_screen { Display::Flex } else { Display::None });
    if show_screen {
        let items = pause_items(dead);
        let sel = play.pause_sel.min(items.len().saturating_sub(1));
        let pause_sig = (dead, play.has_save, sel, show_screen, play.rec.sim.clock.tick / 60);
        let text_dirty = *last_pause_sig != Some(pause_sig);
        if text_dirty {
            *last_pause_sig = Some(pause_sig);
            let (title, title_col, sub, footer) = if dead {
                ("YOU DIED", COL_DANGER, "Your run has ended".to_string(), "Arrows navigate  ·  Enter or click select  ·  Esc quit")
            } else {
                let role = if observer { "Observer".to_string() } else { format_player_identity(&a.name, &a.body.t.kind) };
                let place = clean_place_label(&play.rec.sim.map.meta.label);
                let clock = format!("{}  ·  {}", format_hour(play.local_hour()), format_date(play.year, play.local_day_of_year()));
                let sub = if place.is_empty() { format!("{role}  ·  {clock}") } else { format!("{role}  ·  {clock}  ·  {place}") };
                ("PAUSED", COL_ACCENT, sub, "Arrows navigate  ·  Enter or click select  ·  Esc resume")
            };
            set_text(&mut texts, handles.screen_title, title);
            set_tc(&mut text_colors, handles.screen_title, title_col);
            set_text(&mut texts, handles.screen_sub, &sub);
            set_disp(&mut nodes, handles.screen_close, if dead { Display::None } else { Display::Flex });
            set_text(&mut texts, handles.screen_footer, footer);
        }
        let norm_fg = text_color(&defs.ui);
        for (idx, &(row_e, lbl_e, cap_e, key_e)) in handles.pause_rows.iter().enumerate() {
            match items.get(idx) {
                Some(&item) => {
                    set_disp(&mut nodes, row_e, Display::Flex);
                    let selected = idx == sel;
                    let hovered = row_geo.get(row_e).is_ok_and(|(cn, at)| cn.size.y > 0.0 && node_hovered(cursor, cn, at));
                    let is_quit = item == PauseItem::Quit;
                    let bg = if selected {
                        if is_quit { Color::srgba_u8(126, 34, 38, 210) } else { COL_ROW_SELECTED }
                    } else if hovered {
                        COL_ROW_HOVER
                    } else {
                        Color::NONE
                    };
                    let rim = if selected { if is_quit { COL_DANGER } else { COL_ACCENT } } else { Color::NONE };
                    set_bg(&mut bgs, row_e, bg);
                    set_bc(&mut borders, row_e, rim);
                    let missing_save = item == PauseItem::Load && !play.has_save;
                    if text_dirty {
                        let (label, key_str): (&str, String) = match item {
                            PauseItem::Resume => ("Resume", "Esc".into()),
                            PauseItem::Save => ("Quick save", settings.label("save")),
                            PauseItem::Load => ("Load last save", if play.has_save { settings.label("load") } else { "No save".into() }),
                            PauseItem::Controls => ("Controls", settings.label("help")),
                            PauseItem::Settings => ("Settings", settings.label("settings")),
                            PauseItem::MainMenu => ("Main Menu", String::new()),
                            PauseItem::Quit => ("Quit to desktop", if dead { "Esc".into() } else { String::new() }),
                        };
                        set_text(&mut texts, lbl_e, label);
                        set_disp(&mut nodes, cap_e, if key_str.is_empty() { Display::None } else { Display::Flex });
                        if !key_str.is_empty() {
                            set_text(&mut texts, key_e, &key_str);
                            set_tc(&mut text_colors, key_e, if selected && !missing_save { COL_ACCENT } else { COL_MUTED });
                            set_bg(&mut bgs, cap_e, if missing_save { Color::NONE } else { crate::ui::COL_KEYCAP_BG });
                            set_bc(&mut borders, cap_e, if missing_save { Color::NONE } else { crate::ui::COL_KEYCAP_BORDER });
                        }
                    }
                    set_tc(
                        &mut text_colors,
                        lbl_e,
                        if is_quit && (selected || hovered) {
                            COL_DANGER
                        } else if missing_save {
                            COL_MUTED
                        } else {
                            norm_fg
                        },
                    );
                }
                None => set_disp(&mut nodes, row_e, Display::None),
            }
        }
    } else if last_pause_sig.is_some() {
        *last_pause_sig = None;
    }

    let show_tactical = !suppressed && play.party_menu_open && sim::kingdom::can_command_party(&play.rec.sim, i);
    set_disp(&mut nodes, handles.tactical_dock, if show_tactical { Display::Flex } else { Display::None });
    if show_tactical {
        let aid = play.rec.sim.agents[i].id;
        if let Some(c) = sim::kingdom::active_for_agent(&play.rec.sim, aid) {
            let sel_group = play.party_group;
            let ord = c.order_for(sel_group);
            let tac_flash = play.tactical_flash.as_ref().and_then(|(k, until)| (now < *until).then_some(k.as_str()));
            let tac_sig = (play.rec.sim.clock.tick, sel_group, tac_flash.is_some());
            let tac_text_dirty = *last_tactical_sig != Some(tac_sig);
            if tac_text_dirty {
                *last_tactical_sig = Some(tac_sig);
                let (all_n, heavy_n, agile_n) = super::party_member_counts(&play.rec.sim, c);
                set_text(
                    &mut texts,
                    handles.tactical_summary,
                    &format!("{} · {} · {}", ord.move_order.label(), ord.formation.label(), ord.stance.label()),
                );
                let g_labels = [
                    ("party_all", format!("All ({all_n})")),
                    ("party_heavy", format!("Heavy ({heavy_n})")),
                    ("party_agile", format!("Agile ({agile_n})")),
                ];
                for (idx, (act, lbl)) in g_labels.into_iter().enumerate() {
                    let (_, ke, le) = handles.band_group_btns[idx];
                    set_text(&mut texts, ke, &settings.label(act));
                    set_text(&mut texts, le, &lbl);
                }
                for (idx, spec) in BAND_MOVE_SPECS.iter().enumerate() {
                    let (_, ke, _) = handles.band_move_btns[idx];
                    set_text(&mut texts, ke, &settings.label(spec.action));
                }
                set_text(&mut texts, handles.band_form_key, &settings.label("party_formation"));
                set_text(&mut texts, handles.band_stance_key, &settings.label("party_stance"));
            }
            let g_specs = [
                (sim::kingdom::PartyGroup::All, COL_ACCENT),
                (sim::kingdom::PartyGroup::Heavy, COL_WARN),
                (sim::kingdom::PartyGroup::Agile, Color::srgb_u8(110, 210, 255)),
            ];
            let norm_fg = text_color(&defs.ui);
            for (idx, (grp, accent)) in g_specs.into_iter().enumerate() {
                let (be, _, le) = handles.band_group_btns[idx];
                let selected = sel_group == grp;
                let hovered = row_geo.get(be).is_ok_and(|(cn, at)| cn.size.y > 0.0 && node_hovered(cursor, cn, at));
                set_bg(&mut bgs, be, if selected { COL_ROW_SELECTED } else if hovered { COL_ROW_HOVER } else { Color::srgba_u8(20, 27, 38, 215) });
                set_bc(&mut borders, be, if selected { accent } else { Color::srgba_u8(84, 102, 128, 85) });
                set_tc(&mut text_colors, le, if selected { norm_fg } else { COL_MUTED });
            }
            let cur_code = ord.move_order.code();
            for (idx, spec) in BAND_MOVE_SPECS.iter().enumerate() {
                let (be, _, le) = handles.band_move_btns[idx];
                let active = cur_code == spec.code;
                let flashed = tac_flash.is_some_and(|fk| fk.strip_prefix("move:").and_then(|s| s.parse::<usize>().ok()) == Some(idx));
                let hovered = row_geo.get(be).is_ok_and(|(cn, at)| cn.size.y > 0.0 && node_hovered(cursor, cn, at));
                set_bg(
                    &mut bgs,
                    be,
                    if flashed {
                        COL_OK.with_alpha(0.32)
                    } else if active {
                        COL_ROW_SELECTED
                    } else if hovered {
                        COL_ROW_HOVER
                    } else {
                        Color::srgba_u8(20, 27, 38, 215)
                    },
                );
                set_bc(&mut borders, be, if flashed { COL_OK } else if active { COL_ACCENT } else { Color::srgba_u8(84, 102, 128, 85) });
                set_tc(&mut text_colors, le, if active || flashed { norm_fg } else { Color::srgb_u8(192, 204, 220) });
            }
            for (idx, form) in sim::kingdom::Formation::ALL.into_iter().enumerate() {
                let (be, le) = handles.band_form_btns[idx];
                let active = ord.formation == form;
                let flashed = tac_flash.is_some_and(|fk| fk.strip_prefix("form:") == Some(form.name()));
                let hovered = row_geo.get(be).is_ok_and(|(cn, at)| cn.size.y > 0.0 && node_hovered(cursor, cn, at));
                set_bg(
                    &mut bgs,
                    be,
                    if flashed {
                        COL_OK.with_alpha(0.32)
                    } else if active {
                        COL_ROW_SELECTED
                    } else if hovered {
                        COL_ROW_HOVER
                    } else {
                        Color::srgba_u8(20, 27, 38, 215)
                    },
                );
                set_bc(&mut borders, be, if active || flashed { COL_ACCENT } else { Color::srgba_u8(84, 102, 128, 85) });
                set_tc(&mut text_colors, le, if active || flashed { norm_fg } else { COL_MUTED });
            }
            for (idx, st) in sim::kingdom::Stance::ALL.into_iter().enumerate() {
                let (be, le) = handles.band_stance_btns[idx];
                let active = ord.stance == st;
                let flashed = tac_flash.is_some_and(|fk| fk.strip_prefix("stance:") == Some(st.name()));
                let hovered = row_geo.get(be).is_ok_and(|(cn, at)| cn.size.y > 0.0 && node_hovered(cursor, cn, at));
                let st_col = match st {
                    sim::kingdom::Stance::Engage => COL_WARN,
                    sim::kingdom::Stance::Stealth => Color::srgb_u8(110, 210, 255),
                };
                set_bg(
                    &mut bgs,
                    be,
                    if active || flashed {
                        st_col.with_alpha(0.24)
                    } else if hovered {
                        COL_ROW_HOVER
                    } else {
                        Color::srgba_u8(20, 27, 38, 215)
                    },
                );
                set_bc(&mut borders, be, if active || flashed { st_col } else { Color::srgba_u8(84, 102, 128, 85) });
                set_tc(&mut text_colors, le, if active || flashed { st_col } else { COL_MUTED });
            }
        }
    } else if last_tactical_sig.is_some() {
        *last_tactical_sig = None;
    }

    let flash_slot = play.action_flash.as_ref().and_then(|(s, until)| (now < *until).then_some(s.as_str()));
    let (win_w, win_h) = ctx
        .windows
        .iter()
        .next()
        .map(|w| (w.width() as f64, w.height() as f64))
        .or_else(|| ctx.viewport.as_deref().map(|v| (v.0.x as f64, v.0.y as f64)))
        .unwrap_or((1280.0, 720.0));
    let ui_scale = settings.ui_scale.max(0.25) as f32;
    let ui_w = (win_w as f32) / ui_scale;
    let ui_h = (win_h as f32) / ui_scale;
    if !suppressed {
        let cam_info = ctx.cam_q.iter().next();
        let (mx, my, ms) = crate::ui::minimap::rect(win_w, win_h, ui_scale as f64, false, false, &defs.ui);
        let (mx, my, ms) = (mx as f32, my as f32, ms as f32);
        let max_y = (ui_h - 68.0).max(46.0);
        let mut raw_pos: Vec<(usize, [f32; 2])> = Vec::new();
        for (idx, &(row_e, cap_e, _, _, _)) in handles.actions.iter().enumerate() {
            let (flashed, accent, world_p) = match last_action_slots.get(idx) {
                Some((sl, col, wp)) => (flash_slot.is_some_and(|fs| fs == sl.as_str()), *col, *wp),
                None => (false, COL_ACCENT, None),
            };
            let selected = play.focus.active && idx == play.focus.selected;
            let hovered = row_geo.get(row_e).is_ok_and(|(cn, at)| cn.size.y > 0.0 && node_hovered(cursor, cn, at));
            let row_bg = if flashed {
                accent.with_alpha(0.32)
            } else if selected {
                COL_ROW_SELECTED
            } else if hovered {
                COL_ROW_HOVER
            } else {
                Color::srgba_u8(10, 14, 22, 188)
            };
            set_bg(&mut bgs, row_e, row_bg);
            set_bc(&mut borders, row_e, if flashed || selected { accent } else { Color::srgba_u8(140, 162, 192, 72) });
            set_bc(&mut borders, cap_e, if flashed || selected { accent } else { accent.with_alpha(0.45) });
            if world_p.is_some() || last_action_slots.get(idx).is_some() {
                let projected = world_p
                    .and_then(|wp| {
                        cam_info.and_then(|(cam, gt)| cam.world_to_viewport(gt, to_bevy(wp)).ok())
                    })
                    .map(|vp| [vp.x / ui_scale - 54.0, vp.y / ui_scale + 26.0]);
                let mut px = projected.unwrap_or([ui_w * 0.5 + 32.0, ui_h * 0.62 + idx as f32 * 34.0]);
                px[0] = px[0].clamp(20.0, (ui_w - 175.0).max(20.0));
                px[1] = px[1].clamp(46.0, max_y);
                if px[0] < 210.0 && px[1] > ui_h - 135.0 {
                    px[1] = (ui_h - 135.0).max(46.0);
                }
                if px[0] + 175.0 > mx - 8.0 && px[1] + 32.0 > my - 8.0 && px[1] < my + ms + 48.0 {
                    px[1] = my + ms + 48.0;
                }
                raw_pos.push((idx, px));
            }
        }
        let coords: Vec<[f32; 2]> = raw_pos.iter().map(|(_, p)| *p).collect();
        let stacked = stack_action_rows(&coords, 165.0, 36.0, 46.0, max_y);
        for ((idx, _), px) in raw_pos.into_iter().zip(stacked) {
            let row_e = handles.actions[idx].0;
            if let Ok(mut n) = nodes.get_mut(row_e) {
                let (lx, ty) = (Val::Px(px[0].round()), Val::Px(px[1].round()));
                if n.left != lx || n.top != ty {
                    (n.left, n.top) = (lx, ty);
                }
            }
        }
    }

    let hud_key = (
        play.rec.sim.clock.tick,
        play.paused,
        play.sneaking,
        suppressed,
        modal,
        play.focus.active,
        play.focus.selected,
        play.focus.actions.len(),
    );
    let hud_changed = play.last_hud != Some(hud_key);
    let v = vitals(&shown_agent.vitals);
    let v_vals = [v[0].1.clamp(0.0, 1.0), v[1].1.clamp(0.0, 1.0), v[2].1.clamp(0.0, 1.0), v[3].1.clamp(0.0, 1.0)];
    let target_switched = *last_shown_id != Some(shown_agent.id);
    if target_switched {
        *last_shown_id = Some(shown_agent.id);
        play.vitals_disp = v_vals;
        play.vitals_trail = v_vals;
        play.vitals_prev = v_vals;
        play.vitals_gain = [0.0; 4];
    } else if !observer {
        for k in 0..4 {
            let delta = v_vals[k] - play.vitals_prev[k];
            if delta >= 0.02 && k != 1 {
                play.vitals_gain[k] = 1.0;
            }
            play.vitals_prev[k] = v_vals[k];
        }
    }
    let a_health = a.vitals.health;
    let player_id = a.id;
    let a_rank = a.rank;
    let a_p = a.body.p;
    let shown_cargo = shown_agent.cargo;
    let shown_cargo_icon = if shown_agent.cargo_kind == sim::world::CargoKind::Food {
        "food"
    } else {
        sim::act::material(&shown_agent.cargo_material).map_or("bedding", |m| m.icon.as_str())
    };
    if !play.rec.sim.journal.is_empty() {
        let _ = play.rec.sim.drain_journal();
    }
    if !observer && !dead {
        let cur_quests = play.rec.sim.quests_completed;
        let cur_cred: i32 = (0..play.rec.sim.kingdoms.len()).map(|k| sim::kingdom::cred_of(&play.rec.sim, k)).sum();
        if let Some(prev_r) = play.last_rank {
            if (a_rank as u8) > (prev_r as u8) {
                let kname = play
                    .rec
                    .sim
                    .player
                    .and_then(|pi| play.rec.sim.agents[pi].kingdom)
                    .map(|k| title_case(sim::kingdom::name_of(&play.rec.sim.layer, k)))
                    .unwrap_or_else(|| "the kingdom".into());
                let msg = match a_rank {
                    sim::kingdom::Rank::Ruler => format!("Crowned Ruler of {kname}"),
                    sim::kingdom::Rank::Warden => format!("Promoted to Warden of {kname}"),
                    _ => format!("Welcome to {kname}"),
                };
                *notice = crate::ui::hud::Notice::ok(&msg, now + defs.ui.notice_s);
                sound.write(audio::Play::ui("rank_up"));
                view.kick(0.08, 0.9, 0.0, 1.8, 0.0);
            } else if prev_r != sim::kingdom::Rank::Independent
                && a_rank == sim::kingdom::Rank::Independent
                && (0..play.rec.sim.kingdoms.len()).any(|k| sim::kingdom::is_exiled(&play.rec.sim, k))
            {
                *notice = crate::ui::hud::Notice::warn("Exiled", now + defs.ui.notice_s);
                sound.write(audio::Play::ui("ui_alert"));
                view.kick(0.35, -1.2, 2.0, 1.8, 0.0);
            }
        }
        if cur_quests > play.last_quests_completed {
            *notice = crate::ui::hud::Notice::ok("Quest completed", now + defs.ui.notice_s);
            sound.write(audio::Play::ui("ui_quest"));
            view.kick(0.05, 0.6, 0.0, 1.2, 0.0);
        }
        play.last_rank = Some(a_rank);
        play.last_quests_completed = cur_quests;
        play.last_cred_total = cur_cred;
    }
    let mut bars_animating = false;
    for k in 0..4 {
        play.vitals_disp[k] = crate::camera::controls::smooth(play.vitals_disp[k], v_vals[k], 0.08, dt);
        if play.vitals_disp[k] > play.vitals_trail[k] {
            play.vitals_trail[k] = play.vitals_disp[k];
        } else {
            play.vitals_trail[k] = crate::camera::controls::smooth(play.vitals_trail[k], play.vitals_disp[k], 0.42, dt);
        }
        play.vitals_gain[k] = (play.vitals_gain[k] - dt * 2.2).max(0.0);
        if (play.vitals_disp[k] - v_vals[k]).abs() > 0.002
            || (play.vitals_trail[k] - play.vitals_disp[k]).abs() > 0.002
            || play.vitals_gain[k] > 0.01
        {
            bars_animating = true;
        }
    }
    let hp_low = v_vals[0] < 0.25;

    let drop = (play.last_health - a_health).max(0.0);
    play.last_health = a_health;
    if !observer {
        if let Some((strength, gain)) = classify_damage(drop, now, &mut play.hurt_acc, &mut play.last_attrition_at) {
            if play.hurt_at.is_none_or(|t| now - t > 0.35) {
                play.hurt_at = Some(now);
                play.hurt_strength = strength;
                sound.write(audio::Play::world("hurt", gain));
                let sign = if ((now * 17.0) as i64) % 2 == 0 { 1.0 } else { -1.0 };
                view.kick(strength * 0.72, -1.8 * strength, sign * 2.4 * strength, 2.0 * strength, -0.04 * strength);
            }
        }
        let active_threat = play.rec.sim.agents.iter().any(|o| {
            o.present
                && !o.sheltered
                && o.vitals.health > 0.0
                && o.mind.react.as_ref().is_some_and(|r| r.at == player_id && matches!(r.does.as_str(), "chase" | "stalk"))
                && sim::geom::dist(o.body.p, a_p) <= 14.0
        });
        if play.hurt_at.is_some() || active_threat {
            *last_danger_at = now.max(1e-3);
        }
        let in_danger = *last_danger_at > 0.0 && (now - *last_danger_at) < 6.0;
        if !suppressed && !modal && !dead && !play.is_stopped() && a_health > 0.0 && a_health < 0.25 && in_danger && now >= play.next_heartbeat {
            let fade = (1.0 - ((now - *last_danger_at) / 6.0).clamp(0.0, 1.0)).clamp(0.0, 1.0);
            let period = 0.85 + a_health * 2.2 + (1.0 - fade) * 0.65;
            play.next_heartbeat = now + period;
            sound.write(audio::Play::ui_soft("heartbeat", (((0.26 - a_health) * 1.4) * fade).clamp(0.08, 0.34) as f32));
        }
    }
    let u = play.hurt_at.map_or(0.0, |t| (1.0 - (now - t) / d.flash_s).clamp(0.0, 1.0));
    if u == 0.0 {
        play.hurt_at = None;
        play.hurt_from = None;
    }
    let strength = u * u * play.hurt_strength;
    let fc = d.flash_colour;
    let low_hp_pulse = if !observer && !dead && !suppressed && a_health > 0.0 && a_health < 0.25 {
        let severity = ((0.25 - a_health) / 0.25).clamp(0.0, 1.0);
        let beat = (0.5 + 0.5 * (now * 4.5).sin()).powi(2);
        severity * (0.25 + 0.55 * beat)
    } else {
        0.0
    };
    let (want_bg, want_vig) = if strength > 0.005 {
        (
            Color::srgba_u8(fc[0], fc[1], fc[2], (strength * d.flash_alpha * 0.22 * u8::MAX as f64) as u8),
            Color::srgba_u8(fc[0], fc[1], fc[2], (strength * (d.flash_alpha * 1.8).min(0.82) * u8::MAX as f64) as u8),
        )
    } else if low_hp_pulse > 0.02 {
        (
            Color::srgba_u8(fc[0], fc[1], fc[2], (low_hp_pulse * 18.0) as u8),
            Color::srgba_u8(fc[0], fc[1], fc[2], (low_hp_pulse * 175.0) as u8),
        )
    } else {
        (Color::NONE, Color::NONE)
    };
    set_bg(&mut bgs, handles.flash, want_bg);
    if let Ok(mut im) = img_nodes.get_mut(handles.flash) {
        if im.color != want_vig {
            im.color = want_vig;
        }
    }

    let mut edge_weights = [0.0f32; 4];
    let mut best_suspicion: Option<(f32, f32, bool)> = None;
    if !observer && !dead && !suppressed {
        let y = view.cam.yaw.to_radians();
        let fw = [y.sin(), y.cos()];
        let rt = [y.cos(), -y.sin()];
        let mut add_dir = |src: [f64; 2], weight: f32| {
            let dx = src[0] - a_p[0];
            let dy = src[1] - a_p[1];
            let dist = dx.hypot(dy);
            if dist < 1e-4 {
                for w in &mut edge_weights {
                    *w = w.max(weight * 0.5);
                }
            } else {
                let df = ((dx * fw[0] + dy * fw[1]) / dist) as f32;
                let dr = ((dx * rt[0] + dy * rt[1]) / dist) as f32;
                edge_weights[0] = edge_weights[0].max((-dr).max(0.0) * weight);
                edge_weights[1] = edge_weights[1].max(dr.max(0.0) * weight);
                edge_weights[2] = edge_weights[2].max(df.max(0.0) * weight);
                edge_weights[3] = edge_weights[3].max((-df).max(0.0) * weight);
            }
        };
        let rel_angle = |src: [f64; 2]| -> f32 {
            let dx = src[0] - a_p[0];
            let dy = src[1] - a_p[1];
            let dist = dx.hypot(dy);
            if dist < 1e-4 {
                return 0.0;
            }
            let df = ((dx * fw[0] + dy * fw[1]) / dist) as f32;
            let dr = ((dx * rt[0] + dy * rt[1]) / dist) as f32;
            dr.atan2(df)
        };
        if let Some(hp) = play.hurt_from.filter(|_| strength > 0.02) {
            add_dir(hp, (strength * 1.1).clamp(0.0, 1.0) as f32);
            best_suspicion = Some((1.0, rel_angle(hp), true));
        }
        let pid = play.rec.sim.agents[i].id;
        let pulse = (0.72 + 0.28 * (now * 5.2).sin()) as f32;
        noticed.retain(|id, (does, _)| play.rec.sim.agents.get(*id as usize).and_then(|o| o.mind.react.as_ref()).is_some_and(|r| r.at == pid && r.does == *does));
        let walls_ref = ctx.walls.as_ref().map(|w| &w.0);
        let cam_s = ctx.cam_q.iter().next().map(|(_, gt)| crate::camera::from_bevy(gt.translation()));
        for (j, o) in play.rec.sim.agents.iter().enumerate() {
            if !(o.present && !o.sheltered && o.id != pid && o.vitals.health > 0.0 && o.body.indoor == play.rec.sim.agents[i].body.indoor) {
                continue;
            }
            let dist = (o.body.p[0] - a_p[0]).hypot(o.body.p[1] - a_p[1]);
            if dist > 26.0 || (o.mind.react.is_none() && dist > 20.0) {
                continue;
            }
            let can_see_player = play.rec.sim.can_interact_agent(i, j, false);
            let can_see_cam = cam_s.is_none_or(|c| crate::play::tags::camera_can_see(&play.rec.sim, walls_ref, c, j));
            let visible = can_see_player && can_see_cam;
            let falloff = (1.0 - (dist / 26.0)).clamp(0.25, 1.0) as f32;
            let mut susp: Option<(f32, bool)> = None;
            if let Some(r) = o.mind.react.as_ref().filter(|r| r.at == pid) {
                let since = noticed.entry(o.id).or_insert_with(|| (r.does.clone(), now)).1;
                match r.does.as_str() {
                    "chase" | "strike" if visible || dist <= 2.5 => {
                        add_dir(o.body.p, 0.68 * pulse * falloff);
                        susp = Some((1.0, true));
                    }
                    "stalk" | "warn" | "bark" | "recoil" | "shoo" if visible => {
                        if o.mind.telegraph_until > 0.0
                            && matches!(r.does.as_str(), "stalk" | "warn")
                            && !matches!(o.body.mode, sim::body::Mode::Climb { .. })
                        {
                            add_dir(o.body.p, 0.36 * pulse * falloff);
                        }
                        susp = Some((0.86 * falloff, false));
                    }
                    "look" | "wary" if visible && dist <= super::super::NOTICE_ARC_M && (now - since <= LOOK_ARC_S || dist <= 6.5) => {
                        susp = Some((0.55 * falloff, false));
                    }
                    _ => {}
                }
            }
            if susp.is_none() && visible {
                if let Some(aw) = super::super::wary_of(&play.rec.sim.agents[i], o) {
                    susp = Some((((aw as f32) * 0.85).clamp(0.22, 0.82) * falloff, false));
                }
            }
            if let Some((lvl, urg)) = susp {
                if best_suspicion.is_none_or(|(b_lvl, _, _)| lvl > b_lvl) {
                    best_suspicion = Some((lvl, rel_angle(o.body.p), urg));
                }
            }
        }
    }
    for side in 0..4 {
        let w = edge_weights[side].clamp(0.0, 1.0);
        let col = if w <= 0.01 {
            Color::NONE
        } else {
            Color::srgba_u8(224, 42, 42, (w * 185.0) as u8)
        };
        if let Ok(mut im) = img_nodes.get_mut(handles.threat_edges[side]) {
            if im.color != col {
                im.color = col;
            }
        }
    }
    match best_suspicion {
        Some((lvl, ang, urgent)) => {
            set_disp(&mut nodes, handles.suspicion_wrap, Display::Flex);
            let (r, g, b) = if urgent {
                (224u8, 52u8, 48u8)
            } else if lvl < 0.65 {
                let m = ((lvl - 0.22) / 0.43).clamp(0.0, 1.0);
                ((218.0 + 24.0 * m) as u8, (226.0 - 44.0 * m) as u8, (236.0 - 168.0 * m) as u8)
            } else {
                let m = ((lvl - 0.65) / 0.30).clamp(0.0, 1.0);
                ((242.0 - 18.0 * m) as u8, (182.0 - 130.0 * m) as u8, (68.0 - 20.0 * m) as u8)
            };
            let alpha = (lvl.clamp(0.2, 1.0) * 235.0) as u8;
            let col = Color::srgba_u8(r, g, b, alpha);
            if let Ok(mut im) = img_nodes.get_mut(handles.suspicion_arc) {
                if im.color != col {
                    im.color = col;
                }
            }
            if let Ok(mut tf) = transforms.get_mut(handles.suspicion_arc) {
                tf.rotation = Rot2::radians(ang);
            }
            if let Ok(mut im) = img_nodes.get_mut(handles.suspicion_eye) {
                if im.color != col {
                    im.color = col;
                }
            }
            if let Ok(mut en) = nodes.get_mut(handles.suspicion_eye) {
                let ex = 78.0 + ang.sin() * 56.0 - 8.0;
                let ey = 78.0 - ang.cos() * 56.0 - 8.0;
                let (lx, ty) = (Val::Px(ex.round()), Val::Px(ey.round()));
                if en.left != lx || en.top != ty {
                    (en.left, en.top) = (lx, ty);
                }
            }
        }
        None => set_disp(&mut nodes, handles.suspicion_wrap, Display::None),
    }

    let sneak_col = match best_suspicion {
        Some((_, _, true)) => Color::srgba_u8(232, 68, 56, 240),
        Some((_, _, false)) => Color::srgba_u8(244, 190, 74, 236),
        None => Color::srgba_u8(168, 212, 236, 224),
    };
    if let Ok(mut im) = img_nodes.get_mut(handles.sneak_icon) {
        if im.color != sneak_col {
            im.color = sneak_col;
        }
    }
    let show_vitals = !suppressed && !observer;
    if let Some((ref sub_msg, sub_col, until)) = play.observer_subtitle.clone() {
        let rem = until - now;
        if show_vitals && rem > 0.0 {
            let fade = (rem / 0.45).clamp(0.0, 1.0) as f32;
            set_disp(&mut nodes, handles.subtitle_wrap, Display::Flex);
            set_text(&mut texts, handles.subtitle_text, sub_msg);
            let fg = if sub_col == COL_OK { text_color(&defs.ui) } else { sub_col };
            set_tc(&mut text_colors, handles.subtitle_text, fg.with_alpha(fade));
            set_bg(&mut bgs, handles.subtitle_pill, Color::srgba_u8(8, 12, 18, (145.0 * fade) as u8));
        } else {
            if rem <= 0.0 {
                play.observer_subtitle = None;
            }
            set_disp(&mut nodes, handles.subtitle_wrap, Display::None);
        }
    } else {
        set_disp(&mut nodes, handles.subtitle_wrap, Display::None);
    }
    if (show_vitals && (hp_low || bars_animating)) || hud_changed {
        let pulse = (0.5 + 0.5 * (now * 5.0).sin()) as f32;
        let bar_w_full = d.bar_px[0].round();
        let colour = |c: [u8; 3]| Color::srgb_u8(c[0], c[1], c[2]);
        for k in 0..4 {
            let share = play.vitals_disp[k].clamp(0.0, 1.0);
            let trail = play.vitals_trail[k].clamp(share, 1.0);
            if let Ok(mut n) = nodes.get_mut(handles.bars[k]) {
                let w = Val::Px((share * bar_w_full).round() as f32);
                if n.width != w {
                    n.width = w;
                }
            }
            if let Ok(mut tn) = nodes.get_mut(handles.bar_trails[k]) {
                let tw = Val::Px((trail * bar_w_full).round() as f32);
                if tn.width != tw {
                    tn.width = tw;
                }
            }
            let base = d.bar_colours[k];
            let gain_mix = (play.vitals_gain[k] * 0.55) as f32;
            let is_low = share < 0.25;
            let healthy_dim = if !is_low
                && share >= 0.88
                && play.vitals_gain[k] <= 0.01
                && (play.vitals_trail[k] - share).abs() <= 0.01
            {
                0.48f32
            } else {
                0.96f32
            };
            let (want_bar, want_icon) = if is_low && k == 0 {
                let mix = 0.48 * pulse;
                let c = Color::srgb(
                    (base[0] as f32 / 255.0) * (1.0 - mix) + mix,
                    (base[1] as f32 / 255.0) * (1.0 - mix) + mix * 0.2,
                    (base[2] as f32 / 255.0) * (1.0 - mix) + mix * 0.2,
                );
                (c, COL_DANGER)
            } else if is_low && k == 1 {
                let c = Color::srgba_u8(168, 152, 108, 225);
                (c, c)
            } else if is_low {
                (COL_WARN, COL_WARN)
            } else if gain_mix > 0.01 {
                let c = Color::srgb(
                    (base[0] as f32 / 255.0) * (1.0 - gain_mix) + gain_mix * 0.85,
                    (base[1] as f32 / 255.0) * (1.0 - gain_mix) + gain_mix,
                    (base[2] as f32 / 255.0) * (1.0 - gain_mix) + gain_mix * 0.85,
                );
                (c, c)
            } else {
                let c = colour(base).with_alpha(healthy_dim);
                (c, c)
            };
            set_bg(&mut bgs, handles.bars[k], want_bar);
            set_bg(&mut bgs, handles.bar_tracks[k], Color::srgba_u8(d.bar_back[0], d.bar_back[1], d.bar_back[2], (148.0 * healthy_dim) as u8));
            if let Ok(mut im) = img_nodes.get_mut(handles.vital_icons[k]) {
                if im.color != want_icon {
                    im.color = want_icon;
                }
            }
            let show_arrow = is_low && (k == 2 || k == 3);
            set_disp(&mut nodes, handles.trend_arrows[k], if show_arrow { Display::Flex } else { Display::None });
        }
    }
    if !hud_changed {
        return;
    }
    play.last_hud = Some(hud_key);

    set_disp(&mut nodes, handles.vitals_root, if show_vitals { Display::Flex } else { Display::None });
    let show_sneak = !observer && play.sneaking;
    let show_cargo = shown_cargo > 0;
    set_disp(&mut nodes, handles.state_icons_row, if show_sneak || show_cargo { Display::Flex } else { Display::None });
    set_disp(&mut nodes, handles.sneak_icon, if show_sneak { Display::Flex } else { Display::None });
    set_disp(&mut nodes, handles.cargo, if show_cargo { Display::Flex } else { Display::None });
    if show_cargo {
        let ic_name = shown_cargo_icon;
        if let Ok(mut im) = img_nodes.get_mut(handles.cargo_icon) {
            if let Some(h) = ctx.fonts.icon(ic_name) {
                im.image = h;
            }
        }
        let lbl = if shown_cargo > 1 { format!("×{shown_cargo}") } else { String::new() };
        set_text(&mut texts, handles.cargo_text, &lbl);
    }

    let actions: Vec<(&'static str, String, String, Color, &'static str, Option<[f64; 3]>)> = if play.focus.active {
        let sel = play.focus.selected;
        let use_key = settings.label("use");
        play.focus
            .actions
            .iter()
            .take(MAX_ACTION_PROMPTS)
            .enumerate()
            .map(|(idx, fa)| {
                let col = action_accent("use", &fa.cmd, &fa.label);
                let ic = super::actions::prompt_icon(&fa.cmd);
                let key_lbl = if idx == sel { use_key.clone() } else { format!("{}", idx + 1) };
                ("use", key_lbl, fa.label.clone(), col, ic, fa.point.or(play.focus.point))
            })
            .collect()
    } else {
        Vec::new()
    };
    *last_action_slots = actions.iter().map(|(sl, _, _, col, _, wp)| ((*sl).to_string(), *col, *wp)).collect();

    set_disp(&mut nodes, handles.prompt_layer, if suppressed || actions.is_empty() { Display::None } else { Display::Flex });
    for (idx, &(row_e, cap_e, key_e, ic_e, hint_e)) in handles.actions.iter().enumerate() {
        match actions.get(idx) {
            Some((_, k, h, accent, ic_name, _)) => {
                set_disp(&mut nodes, row_e, Display::Flex);
                set_text(&mut texts, key_e, k);
                set_tc(&mut text_colors, key_e, *accent);
                set_bc(&mut borders, cap_e, accent.with_alpha(0.55));
                if let Ok(mut im) = img_nodes.get_mut(ic_e) {
                    if let Some(ih) = ctx.fonts.icon(ic_name) {
                        im.image = ih;
                    }
                    im.color = *accent;
                }
                set_text(&mut texts, hint_e, h);
            }
            None => set_disp(&mut nodes, row_e, Display::None),
        }
    }
}

