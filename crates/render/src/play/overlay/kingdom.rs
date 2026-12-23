use super::*;

pub fn ordered_known_kingdoms(s: &sim::Sim) -> Vec<usize> {
    let observer = s.player.is_none_or(|i| s.agents[i].body.t.person);
    let viewer = if observer { None } else { s.player };
    let mut order: Vec<usize> = (0..s.kingdoms.len())
        .filter(|&k| s.layer.kingdoms[k].members > 0 && s.awareness_of_kingdom(viewer, k) != sim::Awareness::Unknown)
        .collect();
    order.sort_by_key(|&k| sim::kingdom::rank_of(s, k));
    order
}

#[derive(bevy::ecs::system::SystemParam)]
pub struct KingdomCtx<'w, 's> {
    defs: Res<'w, Defs>,
    settings: Res<'w, Settings>,
    help: Option<Res<'w, Help>>,
    plan: Option<Res<'w, Plan>>,
    play: Res<'w, Play>,
    view: Res<'w, crate::camera::controls::View>,
    scroll: Res<'w, AccumulatedMouseScroll>,
    handles: Res<'w, OverlayHandles>,
    windows: Query<'w, 's, &'static Window>,
    viewport: Option<Res<'w, ViewportSize>>,
    panel_geo: Query<'w, 's, (&'static ComputedNode, &'static UiGlobalTransform)>,
}

#[allow(clippy::too_many_arguments)]
pub fn kingdom_panel(
    ctx: KingdomCtx,
    world_gen: Res<crate::WorldGen>,
    mut seen_gen: Local<u64>,
    mut scroll_pos: Query<&mut ScrollPosition>,
    mut nodes: Query<&mut Node>,
    mut texts: Query<&mut Text>,
    mut text_colors: Query<&mut TextColor>,
    mut bgs: Query<&mut BackgroundColor>,
    mut borders: Query<&mut BorderColor>,
    mut last: Local<Option<(u64, bool, bool, u32, u32, usize, usize, Option<(u32, u32)>)>>,
) {
    if *seen_gen != world_gen.0 {
        *seen_gen = world_gen.0;
        *last = None;
    }
    let defs = &ctx.defs;
    let settings = &ctx.settings;
    let help = ctx.help.as_deref();
    let plan = ctx.plan.as_deref();
    let play = &ctx.play;
    let scroll = &ctx.scroll;
    let handles = &ctx.handles;
    let s = &play.rec.sim;
    let observer = s.player.is_none_or(|i| s.agents[i].body.t.person);
    let show = plan.is_some_and(|p| p.big) && !crate::ui::modal_open(settings, help) && !play.blocking_overlay() && play.has_kingdoms();
    let win = ctx.windows.iter().next();
    let (win_w, win_h) = win
        .map(|w| (w.width() as f64, w.height() as f64))
        .or_else(|| ctx.viewport.as_deref().map(|v| (v.0.x as f64, v.0.y as f64)))
        .unwrap_or((1280.0, 800.0));
    let cursor = win.and_then(|w| w.physical_cursor_position());
    let my_k = s.player.and_then(|i| s.agents[i].kingdom);
    let viewer = if observer { None } else { s.player };
    let kingdom_known = |k: usize| s.awareness_of_kingdom(viewer, k) != sim::Awareness::Unknown;
    let mut order_cache: Option<Vec<usize>> = None;
    if show {
        if scroll.delta.y != 0.0 {
            if let (Ok((pn, pat)), Ok(mut sp)) = (ctx.panel_geo.get(handles.kingdom_panel), scroll_pos.get_mut(handles.kingdom_panel)) {
                scroll_node(cursor, scroll, pn, pat, &mut sp);
            }
        }
        let order = order_cache.insert(ordered_known_kingdoms(s));
        for (idx, slot) in handles.kingdom_slots.iter().enumerate() {
            let Some(&k) = order.get(idx) else { continue };
            let is_mine = my_k == Some(k);
            let hovered = ctx.panel_geo.get(slot.card).is_ok_and(|(cn, at)| cn.size.y > 0.0 && node_hovered(cursor, cn, at));
            let (bg, rim) = if hovered {
                (COL_ROW_HOVER, COL_ACCENT)
            } else if is_mine {
                (Color::srgba_u8(28, 46, 66, 205), Color::srgba_u8(116, 184, 248, 120))
            } else {
                (Color::srgba_u8(22, 29, 42, 190), Color::srgba_u8(90, 108, 134, 70))
            };
            set_bg(&mut bgs, slot.card, bg);
            set_bc(&mut borders, slot.card, rim);
            for &(btn_e, _) in &slot.action_btns {
                let btn_hov = ctx.panel_geo.get(btn_e).is_ok_and(|(cn, at)| cn.size.y > 0.0 && node_hovered(cursor, cn, at));
                set_bg(&mut bgs, btn_e, if btn_hov { COL_ROW_SELECTED } else { Color::srgba_u8(28, 38, 54, 225) });
            }
        }
    }
    let flying = ctx.view.mode == crate::camera::Mode::Fly;
    let quest_key = s.active_quest.as_ref().map(|q| (q.giver_id, q.progress));
    let key = (
        s.clock.tick,
        show,
        flying,
        win_w as u32,
        win_h as u32,
        s.discovered_dens.len(),
        s.discovered_kingdoms.len(),
        quest_key,
    );
    if *last == Some(key) {
        return;
    }
    *last = Some(key);
    let disp = if show { Display::Flex } else { Display::None };
    let sw = Val::Px(sidebar_width(win_w, settings.ui_scale) as f32);
    let max_h = Val::Px(((win_h / settings.ui_scale.max(0.25)) - 2.0 * defs.ui.margin).max(120.0) as f32);
    if let Ok(mut n) = nodes.get_mut(handles.kingdom_panel) {
        if n.display != disp || n.width != sw || n.max_height != max_h {
            (n.display, n.width, n.max_height) = (disp, sw, max_h);
        }
    }
    if !show {
        return;
    }
    set_text(
        &mut texts,
        handles.kingdom_sub,
        if observer { "Kingdoms" } else { "Discovered kingdoms" },
    );
    if !observer {
        if let Some(p) = s.player {
            let pa = &s.agents[p];
            let id_lbl = format_player_identity(&pa.name, &pa.body.t.kind);
            let gender_lbl = if pa.gender.is_empty() { "Female".into() } else { title_case(&pa.gender) };
            let home_lbl = match s.player_home_den.or(pa.den).and_then(|di| s.layer.dens.get(di).map(|dn| (di, dn))) {
                Some((di, dn)) => {
                    let tier = s.den_build.get(di).map_or(0, sim::kingdom::DenBuild::tier);
                    let k = title_case(&sim::act::den_label(dn));
                    if tier > 0 { format!("Home: {k} (Tier {tier})") } else { format!("Home: {k}") }
                }
                None => "No Home Den".into(),
            };
            let (rank_bg, rank_fg) = match pa.rank {
                sim::kingdom::Rank::Ruler => (Color::srgba_u8(96, 72, 22, 225), COL_WARN),
                sim::kingdom::Rank::Warden => (Color::srgba_u8(36, 70, 108, 225), COL_ACCENT),
                sim::kingdom::Rank::Member => (Color::srgba_u8(28, 86, 56, 220), COL_OK),
                sim::kingdom::Rank::Independent => (Color::srgba_u8(44, 54, 68, 210), COL_MUTED),
            };
            set_text(&mut texts, handles.char_name, &id_lbl);
            set_bg(&mut bgs, handles.char_rank_pill, rank_bg);
            set_text(&mut texts, handles.char_rank_text, pa.rank.label());
            set_tc(&mut text_colors, handles.char_rank_text, rank_fg);
            set_text(&mut texts, handles.char_meta, &format!("{gender_lbl}  ·  {home_lbl}"));
            for (idx, skill) in sim::skills::Skill::ALL.into_iter().enumerate() {
                let (cap_e, val_e, txt_e) = handles.skill_bars[idx];
                let val = pa.skills.get(skill);
                let cap = pa.skills.cap(skill);
                if let Ok(mut cn) = nodes.get_mut(cap_e) {
                    let w = Val::Percent(cap.clamp(0.0, 100.0) as f32);
                    if cn.width != w {
                        cn.width = w;
                    }
                }
                if let Ok(mut vn) = nodes.get_mut(val_e) {
                    let w = Val::Percent(val.clamp(0.0, 100.0) as f32);
                    if vn.width != w {
                        vn.width = w;
                    }
                }
                let skill_lbl = if val < 15.0 {
                    "Untested"
                } else if val < 35.0 {
                    "Learning"
                } else if val < 60.0 {
                    "Practised"
                } else if val < 82.0 {
                    "Adept"
                } else {
                    "Masterful"
                };
                set_text(&mut texts, txt_e, skill_lbl);
            }
            let mut blines = Vec::new();
            match pa.kingdom {
                Some(k) => {
                    let kname = title_case(sim::kingdom::name_of(&s.layer, k));
                    blines.push(format!("{kname}  ·  {}", pa.rank.label()));
                }
                None => {
                    blines.push("Independent  ·  Explore, find a den, build trust".into());
                }
            }
            if let Some(q) = &s.active_quest {
                blines.push(format!("Quest: {}", q.description));
            }
            if let Some(c) = sim::kingdom::active_for_agent(s, pa.id) {
                let an = title_case(sim::kingdom::name_of(&s.layer, c.attacker));
                let tn = title_case(sim::kingdom::name_of(&s.layer, c.target_kingdom));
                let opp = sim::kingdom::opposing_campaign(s, c);
                let phase = match (c.kind, c.phase) {
                    (sim::kingdom::CampaignKind::Skirmish, sim::kingdom::CampaignPhase::Contesting) => {
                        format!(" · Contesting {:.0}%", ((c.progress + 1.0) * 50.0).clamp(0.0, 100.0))
                    }
                    (sim::kingdom::CampaignKind::Raid, sim::kingdom::CampaignPhase::Returning) => " · Returning with loot".into(),
                    (sim::kingdom::CampaignKind::Defence, _) => match opp {
                        Some(o) if o.kind == sim::kingdom::CampaignKind::Skirmish && o.phase == sim::kingdom::CampaignPhase::Contesting => {
                            format!(" · {:.0}% held", ((1.0 - o.progress) * 50.0).clamp(0.0, 100.0))
                        }
                        Some(o) if o.kind == sim::kingdom::CampaignKind::Raid && o.phase == sim::kingdom::CampaignPhase::Returning => {
                            " · Intercepting raiders".into()
                        }
                        _ => String::new(),
                    },
                    _ => String::new(),
                };
                blines.push(format!("Active {}: {an} vs {tn}{phase}", c.kind.label()));
            }
            set_disp(&mut nodes, handles.player_banner, Display::Flex);
            set_text(&mut texts, handles.player_banner_text, &blines.join("\n"));
        } else {
            set_disp(&mut nodes, handles.player_banner, Display::None);
        }
    } else {
        set_disp(&mut nodes, handles.player_banner, Display::None);
    }
    let norm_fg = text_color(&defs.ui);
    let order = order_cache.as_deref().unwrap_or(&[]);
    for (idx, slot) in handles.kingdom_slots.iter().enumerate() {
        match order.get(idx).copied() {
            Some(k) => {
                let kg = &s.layer.kingdoms[k];
                let st = &s.kingdoms[k];
                let active = s
                    .agents
                    .iter()
                    .enumerate()
                    .filter(|(i, x)| Some(*i) != s.player && x.kingdom == Some(k) && x.den.is_some() && x.present && !sim::kingdom::is_asleep(s, *i) && x.vitals.health > 0.0)
                    .count();
                let player_id = s.player.map(|p| s.agents[p].id);
                let is_mine = my_k == Some(k);
                let scouted = observer
                    || is_mine
                    || s.kingdoms[k].ruler.is_some_and(|rid| {
                        s.agents.iter().enumerate().any(|(ai, ag)| {
                            ag.id == rid && s.awareness_of_agent(viewer, ai) == sim::Awareness::InSight
                        })
                    })
                    || s.den_owners.iter().enumerate().any(|(di, &ok)| {
                        ok == Some(k) && s.is_den_discovered(di)
                    });
                let ruler = if !scouted {
                    "Leadership unseen".into()
                } else {
                    sim::kingdom::ruler_of(s, k).map_or_else(
                        || "No Ruler".into(),
                        |r| {
                            if Some(r.id) == player_id {
                                "Ruled by you".into()
                            } else {
                                format!("Ruled by {} ({})", r.name, title_case(&r.body.t.kind))
                            }
                        },
                    )
                };
                let shown_dip = if let Some(mk) = my_k.filter(|&mk| mk != k) {
                    Some(sim::kingdom::diplomacy_of(s, mk, k))
                } else {
                    let max_dip = sim::kingdom::neighbors(s, k)
                        .into_iter()
                        .map(|nb| sim::kingdom::diplomacy_of(s, k, nb))
                        .max_by_key(|d| *d as u8);
                    max_dip.filter(|&d| d != sim::kingdom::Diplomacy::Peace)
                };
                set_disp(&mut nodes, slot.card, Display::Flex);
                set_bg(&mut bgs, slot.swatch, kingdom_color(k));
                set_text(&mut texts, slot.name, &title_case(&kg.name));
                set_tc(&mut text_colors, slot.name, norm_fg);
                set_disp(&mut nodes, slot.you_pill, if is_mine { Display::Flex } else { Display::None });
                if let Some(dip) = shown_dip {
                    let (lbl, bg, fg) = match dip {
                        sim::kingdom::Diplomacy::Peace => ("PEACE", Color::srgba_u8(28, 76, 52, 210), COL_OK),
                        sim::kingdom::Diplomacy::Tense => ("TENSE", Color::srgba_u8(96, 66, 20, 220), COL_WARN),
                        sim::kingdom::Diplomacy::War => ("WAR", Color::srgba_u8(126, 30, 30, 225), COL_DANGER),
                    };
                    set_disp(&mut nodes, slot.dip_pill, Display::Flex);
                    set_bg(&mut bgs, slot.dip_pill, bg);
                    set_text(&mut texts, slot.dip_text, lbl);
                    set_tc(&mut text_colors, slot.dip_text, fg);
                } else {
                    set_disp(&mut nodes, slot.dip_pill, Display::None);
                }
                let pop_line = if scouted {
                    format!("{active}/{} active  ·  Stash {}", kg.members, st.stash)
                } else {
                    let size_lbl = if kg.members <= 4 {
                        "Small band"
                    } else if kg.members <= 9 {
                        "Steady band"
                    } else {
                        "Large band"
                    };
                    format!("{size_lbl}  ·  Stash unknown")
                };
                let mut stat_lines = vec![ruler, pop_line];
                if !observer && !is_mine {
                    let cred = sim::kingdom::cred_of(s, k);
                    let lbl = standing_label(cred, sim::kingdom::def().join_cred, sim::kingdom::is_exiled(s, k));
                    stat_lines.push(format!("Standing: {lbl}"));
                }
                if my_k.is_none() || is_mine {
                    let mut rivals: Vec<String> = sim::kingdom::neighbors(s, k)
                        .into_iter()
                        .filter_map(|nb| {
                            let d = sim::kingdom::diplomacy_of(s, k, nb);
                            (d != sim::kingdom::Diplomacy::Peace && kingdom_known(nb))
                                .then(|| format!("{} with {}", d.label(), title_case(sim::kingdom::name_of(&s.layer, nb))))
                        })
                        .collect();
                    rivals.truncate(2);
                    stat_lines.extend(rivals);
                }
                for (ci, c) in s.campaigns.iter().enumerate().filter(|(_, c)| c.attacker == k) {
                    if !observer && !is_mine && s.awareness_of_party(viewer, ci) != sim::Awareness::InSight {
                        continue;
                    }
                    let tn = if kingdom_known(c.target_kingdom) {
                        title_case(sim::kingdom::name_of(&s.layer, c.target_kingdom))
                    } else {
                        "Uncharted band".into()
                    };
                    let extra = match (c.kind, c.phase) {
                        (sim::kingdom::CampaignKind::Skirmish, sim::kingdom::CampaignPhase::Contesting) => {
                            format!(" · {:.0}%", ((c.progress + 1.0) * 50.0).clamp(0.0, 100.0))
                        }
                        (sim::kingdom::CampaignKind::Raid, sim::kingdom::CampaignPhase::Returning) => " · returning".into(),
                        _ => String::new(),
                    };
                    stat_lines.push(format!("{} vs {tn} ({}){extra}", c.kind.label(), c.members.len()));
                    if stat_lines.len() >= 6 {
                        break;
                    }
                }
                set_disp(&mut nodes, slot.stats, Display::Flex);
                set_text(&mut texts, slot.stats, &stat_lines.join("\n"));
                let acts = card_actions(s, k);
                set_disp(&mut nodes, slot.actions_row, if acts.is_empty() { Display::None } else { Display::Flex });
                for (bidx, &(btn_e, lbl_e)) in slot.action_btns.iter().enumerate() {
                    match acts.get(bidx) {
                        Some((lbl, _, col)) => {
                            set_disp(&mut nodes, btn_e, Display::Flex);
                            set_text(&mut texts, lbl_e, lbl);
                            set_tc(&mut text_colors, lbl_e, *col);
                            set_bc(&mut borders, btn_e, *col);
                        }
                        None => set_disp(&mut nodes, btn_e, Display::None),
                    }
                }
            }
            None => set_disp(&mut nodes, slot.card, Display::None),
        }
    }
    set_disp(&mut nodes, handles.chronicle_block, if s.chronicle.is_empty() { Display::None } else { Display::Flex });
    if !s.chronicle.is_empty() {
        let start = s.chronicle.len().saturating_sub(6);
        let lines: Vec<String> = s.chronicle[start..].iter().rev().map(|e| format!("• {} {}", e.local, e.text)).collect();
        set_text(&mut texts, handles.chronicle_text, &lines.join("\n"));
    }
}

