use super::*;
use super::species::{species_icon_name, species_meta_line, species_profile};
use crate::play::boot::Boot;
use crate::ui::settings::{node_hovered, Settings};
use crate::ui::{scroll_node, set_bc, set_bg, set_tc, set_text, COL_DANGER, COL_OK};
use bevy::app::AppExit;
use bevy::ecs::system::SystemParam;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::input::mouse::AccumulatedMouseScroll;
use bevy::input::ButtonState;
use bevy::ui::UiGlobalTransform;
use bevy::window::Ime;
use loading::{LaunchTarget, PendingLaunch};

fn trigger_search(d: &MenuDef, menu: &mut MenuState) {
    menu.location = None;
    menu.pick.cancel_search();
    let trimmed = menu.address.trim().to_string();
    if trimmed.is_empty() {
        menu.status = "Enter an address, street, or neighbourhood.".into();
        return;
    }
    menu.address = trimmed.clone();
    if let Some((lat, lon)) = picker::parse_latlon(&trimmed) {
        menu.pick.go(lat, lon, d);
        menu.set_location(d, lat, lon, format!("{lat:.6}, {lon:.6}"));
        menu.status.clear();
        return;
    }
    picker::search(menu, trimmed);
}


#[derive(SystemParam)]
pub struct MenuInput<'w, 's> {
    time: Res<'w, Time<Real>>,
    keys: Res<'w, ButtonInput<KeyCode>>,
    buttons: Res<'w, ButtonInput<MouseButton>>,
    scroll: Res<'w, AccumulatedMouseScroll>,
    typed: MessageReader<'w, 's, KeyboardInput>,
    ime: MessageReader<'w, 's, Ime>,
    windows: Query<'w, 's, &'static Window, With<PrimaryWindow>>,
}

#[derive(SystemParam)]
pub struct MenuUiMut<'w, 's> {
    nodes: Query<'w, 's, &'static mut Node>,
    texts: Query<'w, 's, &'static mut Text>,
    text_colors: Query<'w, 's, &'static mut TextColor>,
    bgs: Query<'w, 's, &'static mut BackgroundColor>,
    borders: Query<'w, 's, &'static mut BorderColor>,
    img_nodes: Query<'w, 's, &'static mut ImageNode>,
}

fn launch_resumable(commands: &mut Commands, save: &ResumableSave, next_state: &mut NextState<AppState>) {
    let boot = Boot {
        load: Some(save.slot.clone()),
        kind: Some(save.species.clone()),
        name: Some(save.name.clone()),
        ..Default::default()
    };
    let req = PendingLaunch {
        lat: save.lat,
        lon: save.lon,
        half: save.half,
        label: save.place.clone(),
        dir: save.dir.clone(),
        map_path: save.map_path.clone(),
        species: Some(save.species.clone()),
        name: Some(save.name.clone()),
        boot: Some(boot),
        when: Default::default(),
        fov: None,
        cam_override: None,
        top: None,
        abs: false,
        explicit_cam: false,
        explicit_time: false,
        sheet: false,
        headless: false,
        skip_build: true,
    };
    commands.insert_resource(LaunchTarget(req));
    next_state.set(AppState::LoadingWorld);
}

#[derive(SystemParam)]
pub struct MenuUiQueries<'w, 's> {
    btn_geo: Query<'w, 's, (&'static MenuBtn, &'static ComputedNode, &'static UiGlobalTransform)>,
    card_geo: Query<'w, 's, (&'static SpeciesCardBtn, &'static ComputedNode, &'static UiGlobalTransform), Without<MenuBtn>>,
    scroll_q: Query<'w, 's, (&'static ComputedNode, &'static UiGlobalTransform, &'static mut ScrollPosition), (With<SpeciesScroll>, Without<MenuBtn>, Without<SpeciesCardBtn>)>,
}

pub(super) fn collect_typed_text<'a>(
    typed: impl IntoIterator<Item = &'a KeyboardInput>,
    ime: impl IntoIterator<Item = &'a Ime>,
    shortcut_ctrl: bool,
) -> (String, usize) {
    let mut text_in = String::new();
    let mut back_count = 0usize;
    for k in typed {
        if k.state != ButtonState::Pressed {
            continue;
        }
        match &k.logical_key {
            Key::Backspace => back_count += 1,
            Key::Space => {
                if !shortcut_ctrl {
                    text_in.push(' ');
                }
            }
            _ => {
                if shortcut_ctrl {
                    continue;
                }
                if let Some(t) = k.text.as_deref() {
                    text_in.extend(t.chars().filter(|ch| !ch.is_control()));
                } else if let Key::Character(c) = &k.logical_key {
                    text_in.extend(c.chars().filter(|ch| !ch.is_control()));
                }
            }
        }
    }
    if !shortcut_ctrl {
        for ev in ime {
            if let Ime::Commit { value, .. } = ev {
                text_in.extend(value.chars().filter(|ch| !ch.is_control()));
            }
        }
    }
    (text_in, back_count)
}

pub(super) fn edit_text_field(
    field: &mut String,
    all_selected: &mut bool,
    clipboard: &mut String,
    max_chars: usize,
    text_in: &str,
    back_count: usize,
    shortcut_ctrl: bool,
    select_all: bool,
    copy: bool,
    paste: bool,
    clear_key: bool,
) {
    if select_all {
        *all_selected = !field.is_empty();
        return;
    }
    if copy {
        if !field.is_empty() {
            *clipboard = field.clone();
        }
        return;
    }
    if paste {
        if !clipboard.is_empty() {
            if *all_selected {
                field.clear();
                *all_selected = false;
            }
            for ch in clipboard.chars().filter(|ch| !ch.is_control()) {
                if field.chars().count() >= max_chars {
                    break;
                }
                field.push(ch);
            }
        }
        return;
    }
    let clear_all = clear_key || (back_count > 0 && (*all_selected || shortcut_ctrl));
    if clear_all {
        field.clear();
        *all_selected = false;
        if text_in.is_empty() {
            return;
        }
    } else if back_count > 0 {
        for _ in 0..back_count {
            field.pop();
        }
    }
    if !text_in.is_empty() {
        if *all_selected {
            field.clear();
            *all_selected = false;
        }
        for ch in text_in.chars() {
            if field.chars().count() >= max_chars {
                break;
            }
            field.push(ch);
        }
    }
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn update_menu(
    mut commands: Commands,
    d: Res<MenuDef>,
    defs: Res<crate::defs::Defs>,
    fonts: Res<UiFonts>,
    root_res: Res<AssetRoot>,
    mut inp: MenuInput,
    mut settings: ResMut<Settings>,
    mut menu: ResMut<MenuState>,
    handles: Option<Res<MenuUiHandles>>,
    mut q: MenuUiQueries,
    mut next_state: ResMut<NextState<AppState>>,
    mut exit: MessageWriter<AppExit>,
    mut ui: MenuUiMut,
) {
    let Some(handles) = handles else { return };
    let keys = &inp.keys;
    let buttons = &inp.buttons;
    let scroll = &inp.scroll;
    let time = &inp.time;
    let typed = &mut inp.typed;
    let ime = &mut inp.ime;
    let windows = &inp.windows;
    let btn_geo = &q.btn_geo;
    let card_geo = &q.card_geo;

    let answer = menu.pick.found.lock().ok().and_then(|mut f| f.take());
    if let Some(a) = answer {
        match a {
            Ok(hit) => {
                menu.pick.go(hit.lat, hit.lon, &d);
                if hit.precision == sources::geocode::Precision::Street {
                    menu.status = "House not found. Showing street only. Click the map to set a pin.".into();
                } else {
                    menu.set_location(&d, hit.lat, hit.lon, hit.label);
                    menu.status.clear();
                }
            }
            Err(e) => {
                menu.status = format!("Not found: {e}");
            }
        }
    }

    let modal_blocked = settings.open || settings.closed_frame;
    let cursor = if modal_blocked {
        None
    } else {
        windows.single().ok().and_then(|w| w.physical_cursor_position())
    };

    if !modal_blocked {
        if menu.screen == MenuScreen::Wildlife {
            for (cn, at, mut sp) in &mut q.scroll_q {
                scroll_node(cursor, scroll, cn, at, &mut sp);
            }
        }

        let ctrl = keys.pressed(KeyCode::ControlLeft) || keys.pressed(KeyCode::ControlRight);
        let alt = keys.pressed(KeyCode::AltLeft) || keys.pressed(KeyCode::AltRight);
        let shortcut_ctrl = ctrl && !alt;
        if menu.focused_field != MenuField::None {
            let typed_events: Vec<KeyboardInput> = typed.read().cloned().collect();
            let ime_events: Vec<Ime> = ime.read().cloned().collect();
            let (text_in, back_count) = collect_typed_text(&typed_events, &ime_events, shortcut_ctrl);
            let select_all = shortcut_ctrl && keys.just_pressed(KeyCode::KeyA);
            let copy = shortcut_ctrl && keys.just_pressed(KeyCode::KeyC);
            let paste = shortcut_ctrl && keys.just_pressed(KeyCode::KeyV);
            let clear_key = keys.just_pressed(KeyCode::Delete) || (shortcut_ctrl && keys.just_pressed(KeyCode::KeyU));
            if keys.just_pressed(KeyCode::ArrowLeft) || keys.just_pressed(KeyCode::ArrowRight) {
                menu.all_selected = false;
            }
            let menu_ref = &mut *menu;
            match menu_ref.focused_field {
                MenuField::Address => {
                    let previous = menu_ref.address.clone();
                    edit_text_field(
                        &mut menu_ref.address,
                        &mut menu_ref.all_selected,
                        &mut menu_ref.clipboard,
                        120,
                        &text_in,
                        back_count,
                        shortcut_ctrl,
                        select_all,
                        copy,
                        paste,
                        clear_key,
                    );
                    if previous != menu_ref.address {
                        menu_ref.pick.cancel_search();
                        menu_ref.location = None;
                        menu_ref.status.clear();
                    }
                    if keys.just_pressed(KeyCode::Enter) {
                        menu_ref.all_selected = false;
                        trigger_search(&d, menu_ref);
                    }
                    if keys.just_pressed(KeyCode::Escape) {
                        menu_ref.all_selected = false;
                        menu_ref.focused_field = MenuField::None;
                    }
                }
                MenuField::Name => {
                    let prev = menu_ref.name.clone();
                    edit_text_field(
                        &mut menu_ref.name,
                        &mut menu_ref.all_selected,
                        &mut menu_ref.clipboard,
                        24,
                        &text_in,
                        back_count,
                        shortcut_ctrl,
                        select_all,
                        copy,
                        paste,
                        clear_key,
                    );
                    if menu_ref.name != prev {
                        menu_ref.name_custom = !menu_ref.name.trim().is_empty();
                    }
                    if keys.just_pressed(KeyCode::Enter) || keys.just_pressed(KeyCode::Escape) {
                        menu_ref.all_selected = false;
                        menu_ref.focused_field = MenuField::None;
                    }
                }
                MenuField::None => {}
            }
        } else {
            typed.clear();
            ime.clear();
            menu.all_selected = false;
            if keys.just_pressed(KeyCode::Escape) {
                match menu.screen {
                    MenuScreen::Threshold => {}
                    MenuScreen::Territory => menu.screen = MenuScreen::Threshold,
                    MenuScreen::Wildlife => menu.screen = MenuScreen::Territory,
                }
            } else if keys.just_pressed(KeyCode::Enter) {
                match menu.screen {
                    MenuScreen::Threshold => {
                        if let Some(save) = menu.resumable.clone() {
                            launch_resumable(&mut commands, &save, &mut next_state);
                            return;
                        }
                        menu.screen = MenuScreen::Territory;
                        menu.focused_field = MenuField::Address;
                        menu.all_selected = false;
                    }
                    MenuScreen::Territory => {
                        if menu.location.is_some() {
                            menu.screen = MenuScreen::Wildlife;
                        }
                    }
                    MenuScreen::Wildlife => {
                        if let Some(loc) = menu.location.clone() {
                            let req = PendingLaunch::from_menu(
                                &root_res.0,
                                &d,
                                loc.lat,
                                loc.lon,
                                loc.label,
                                menu.selected_species().to_string(),
                                menu.effective_name(),
                                menu.gender_key().to_string(),
                            );
                            let dest = if req.skip_build { AppState::LoadingWorld } else { AppState::Building };
                            commands.insert_resource(LaunchTarget(req));
                            next_state.set(dest);
                            return;
                        }
                    }
                }
            }
        }

        if buttons.just_pressed(MouseButton::Left) {
            let mut hit_btn = None;
            for (&btn, cn, at) in btn_geo {
                if cn.size.y > 0.0 && node_hovered(cursor, cn, at) {
                    hit_btn = Some(btn);
                    break;
                }
            }
            if let Some(btn) = hit_btn {
                match btn {
                    MenuBtn::Continue => {
                        if let Some(save) = menu.resumable.clone() {
                            launch_resumable(&mut commands, &save, &mut next_state);
                            return;
                        }
                    }
                    MenuBtn::NewTerritory => {
                        menu.focused_field = MenuField::Address;
                        menu.all_selected = false;
                        menu.screen = MenuScreen::Territory;
                    }
                    MenuBtn::Settings => {
                        menu.focused_field = MenuField::None;
                        menu.all_selected = false;
                        settings.open_modal(&defs);
                    }
                    MenuBtn::Quit => {
                        exit.write(AppExit::Success);
                        return;
                    }
                    MenuBtn::BackToThreshold => {
                        menu.focused_field = MenuField::None;
                        menu.all_selected = false;
                        menu.screen = MenuScreen::Threshold;
                    }
                    MenuBtn::AddressInput => {
                        menu.focused_field = MenuField::Address;
                        menu.all_selected = false;
                    }
                    MenuBtn::Search => {
                        menu.focused_field = MenuField::None;
                        menu.all_selected = false;
                        trigger_search(&d, &mut menu);
                    }
                    MenuBtn::ToWildlife => {
                        if menu.location.is_some() {
                            menu.focused_field = MenuField::None;
                            menu.all_selected = false;
                            menu.screen = MenuScreen::Wildlife;
                        }
                    }
                    MenuBtn::BackToTerritory => {
                        menu.focused_field = MenuField::Address;
                        menu.all_selected = false;
                        menu.screen = MenuScreen::Territory;
                    }
                    MenuBtn::NameInput => {
                        menu.focused_field = MenuField::Name;
                        menu.all_selected = false;
                    }
                    MenuBtn::RandomName => {
                        menu.name_seed = menu.name_seed.wrapping_add(1);
                        menu.name_custom = false;
                        menu.sync_default_name();
                    }
                    MenuBtn::GenderFemale => {
                        menu.female = true;
                        menu.sync_default_name();
                    }
                    MenuBtn::GenderMale => {
                        menu.female = false;
                        menu.sync_default_name();
                    }
                    MenuBtn::Play => {
                        if let Some(loc) = menu.location.clone() {
                            let req = PendingLaunch::from_menu(
                                &root_res.0,
                                &d,
                                loc.lat,
                                loc.lon,
                                loc.label,
                                menu.selected_species().to_string(),
                                menu.effective_name(),
                                menu.gender_key().to_string(),
                            );
                            let dest = if req.skip_build { AppState::LoadingWorld } else { AppState::Building };
                            commands.insert_resource(LaunchTarget(req));
                            next_state.set(dest);
                            return;
                        }
                    }
                }
            } else if menu.screen == MenuScreen::Wildlife {
                let mut hit_card = None;
                for (&SpeciesCardBtn(idx), cn, at) in card_geo {
                    if cn.size.y > 0.0 && node_hovered(cursor, cn, at) && idx < menu.species.len() {
                        hit_card = Some(idx);
                        break;
                    }
                }
                if let Some(idx) = hit_card {
                    menu.focused_field = MenuField::None;
                    menu.selected_idx = idx;
                    menu.sync_default_name();
                }
            }
        }
    } else {
        typed.clear();
        ime.clear();
    }

    let text_col = Color::srgb_u8(d.text[0], d.text[1], d.text[2]);
    let border_col = Color::srgba_u8(d.panel_border[0], d.panel_border[1], d.panel_border[2], 120);
    let focus_col = Color::srgb_u8(d.border_focus[0], d.border_focus[1], d.border_focus[2]);
    let blink = ((time.elapsed_secs_f64() * 2.0) as u64).is_multiple_of(2);

    let nodes = &mut ui.nodes;
    let texts = &mut ui.texts;
    let text_colors = &mut ui.text_colors;
    let bgs = &mut ui.bgs;
    let borders = &mut ui.borders;
    let img_nodes = &mut ui.img_nodes;

    set_disp(nodes, handles.screen_threshold, if menu.screen == MenuScreen::Threshold { Display::Flex } else { Display::None });
    set_disp(nodes, handles.screen_territory, if menu.screen == MenuScreen::Territory { Display::Flex } else { Display::None });
    set_disp(nodes, handles.screen_wildlife, if menu.screen == MenuScreen::Wildlife { Display::Flex } else { Display::None });

    if let Some(save) = &menu.resumable {
        set_disp(nodes, handles.continue_btn, Display::Flex);
        let (place_head, _) = place_head_and_sub(&save.place);
        let sub = format!("{} · {} · {}", save.name, species_label(&save.species), place_head);
        set_text(texts, handles.continue_sub, &sub);
    } else {
        set_disp(nodes, handles.continue_btn, Display::None);
    }

    let default_active = if menu.resumable.is_some() { MenuBtn::Continue } else { MenuBtn::NewTerritory };
    for &(kind, row_e, bar_e, lbl_e) in &handles.nav_rows {
        let hovered = btn_geo
            .iter()
            .find(|(b, _, _)| **b == kind)
            .is_some_and(|(_, cn, at)| cn.size.y > 0.0 && node_hovered(cursor, cn, at));
        let active = hovered || kind == default_active;
        set_bg(bgs, bar_e, if hovered { COL_GOLD } else if active { Color::srgba_u8(232, 198, 124, 190) } else { Color::NONE });
        set_tc(text_colors, lbl_e, if hovered { COL_TITLE } else if active { COL_PARCHMENT } else { COL_MUTED });
        let _ = row_e;
    }

    let addr_focused = menu.focused_field == MenuField::Address && !modal_blocked;
    let addr_selected = addr_focused && menu.all_selected && !menu.address.is_empty();
    let addr_disp = if menu.address.is_empty() {
        if addr_focused && blink { "|".to_string() } else { "Search address or place…".to_string() }
    } else if addr_focused && !addr_selected && blink {
        format!("{}|", menu.address)
    } else {
        menu.address.clone()
    };
    set_text(texts, handles.address_text, &addr_disp);
    set_tc(text_colors, handles.address_text, if menu.address.is_empty() { COL_MUTED } else if addr_selected { COL_GOLD } else { text_col });
    set_bg(bgs, handles.address_box, if addr_selected { Color::srgb_u8(38, 52, 74) } else { Color::srgb_u8(16, 22, 34) });
    set_bc(borders, handles.address_box, if addr_focused { focus_col } else { border_col });

    if let Some(loc) = &menu.location {
        let (head, sub) = place_head_and_sub(&loc.label);
        set_text(texts, handles.territory_name, &head);
        set_text(texts, handles.territory_sub, &sub);
        let built = loc.ready;
        let wet = menu.pick.water_share.filter(|s| *s > picker::WATER_WARN_SHARE);
        let ready = match wet {
            Some(s) => format!("{:.0}% water · Move the pin onto land", s * 100.0),
            None if built => "500 × 500 m · Ready to enter".to_string(),
            None => "500 × 500 m · Real-world terrain".to_string(),
        };
        set_text(texts, handles.territory_ready, &ready);
        set_tc(text_colors, handles.territory_ready, if wet.is_some() { COL_DANGER } else if built { COL_OK } else { COL_GOLD });
        set_text(texts, handles.territory_char, "Real-world streets, gardens, trees & hidden cover");
        set_text(texts, handles.back_territory_label, &format!("Neighbourhood: {head}"));
    } else {
        set_text(texts, handles.territory_name, "Pick a Neighbourhood");
        set_text(texts, handles.territory_sub, "Click the map or search");
        set_text(texts, handles.territory_ready, "500 × 500 m · 25 ha");
        set_tc(text_colors, handles.territory_ready, COL_MUTED);
        set_text(texts, handles.territory_char, "Select any address on Earth to scout local wildlife");
    }

    set_text(texts, handles.status_text, &menu.status);
    let err_status = menu.status.to_ascii_lowercase().contains("not found") || menu.status.to_ascii_lowercase().contains("error");
    set_tc(text_colors, handles.status_text, if err_status { COL_DANGER } else { COL_GOLD });

    for (idx, &(slot_e, icon_e, lbl_e)) in handles.preview_slots.iter().enumerate() {
        match menu.species.get(idx) {
            Some(sp) => {
                set_disp(nodes, slot_e, Display::Flex);
                set_text(texts, lbl_e, &species_label(sp));
                if let Ok(mut img) = img_nodes.get_mut(icon_e) {
                    if let Some(h) = fonts.icon(species_icon_name(sp)) {
                        img.image = h;
                    }
                    img.color = COL_PARCHMENT;
                }
            }
            None => set_disp(nodes, slot_e, Display::None),
        }
    }

    let can_play = menu.location.is_some();
    let to_w_hover = can_play
        && btn_geo
            .iter()
            .find(|(b, _, _)| **b == MenuBtn::ToWildlife)
            .is_some_and(|(_, cn, at)| cn.size.y > 0.0 && node_hovered(cursor, cn, at));
    set_bg(
        bgs,
        handles.to_wildlife_btn,
        if !can_play {
            Color::srgba_u8(28, 36, 48, 170)
        } else if to_w_hover {
            Color::srgb_u8(d.button_primary_hover[0], d.button_primary_hover[1], d.button_primary_hover[2])
        } else {
            Color::srgb_u8(d.button_primary[0], d.button_primary[1], d.button_primary[2])
        },
    );
    set_tc(text_colors, handles.to_wildlife_label, if can_play { COL_DARK_INK } else { COL_MUTED });

    let name_focused = menu.focused_field == MenuField::Name && !modal_blocked;
    let name_selected = name_focused && menu.all_selected && !menu.name.is_empty();
    let name_disp = if menu.name.is_empty() {
        if name_focused && blink { "|".to_string() } else { "Name…".to_string() }
    } else if name_focused && !name_selected && blink {
        format!("{}|", menu.name)
    } else {
        menu.name.clone()
    };
    set_text(texts, handles.name_text, &name_disp);
    set_tc(text_colors, handles.name_text, if menu.name.is_empty() { COL_MUTED } else if name_selected { COL_GOLD } else { text_col });
    set_bg(bgs, handles.name_box, if name_selected { Color::srgb_u8(38, 52, 74) } else { Color::srgb_u8(16, 22, 34) });
    set_bc(borders, handles.name_box, if name_focused { focus_col } else { border_col });

    set_bg(bgs, handles.gender_f_btn, if menu.female { Color::srgba_u8(232, 198, 124, 34) } else { Color::NONE });
    set_tc(text_colors, handles.gender_f_text, if menu.female { COL_TITLE } else { COL_MUTED });
    set_bg(bgs, handles.gender_m_btn, if !menu.female { Color::srgba_u8(232, 198, 124, 34) } else { Color::NONE });
    set_tc(text_colors, handles.gender_m_text, if !menu.female { COL_TITLE } else { COL_MUTED });

    set_text(
        texts,
        handles.wildlife_count,
        &if menu.species.is_empty() { String::new() } else { format!("{} native", menu.species.len()) },
    );

    for (idx, &(row_e, bar_e, icon_e, name_e)) in handles.species_cards.iter().enumerate() {
        match menu.species.get(idx) {
            Some(sp) => {
                set_disp(nodes, row_e, Display::Flex);
                let selected = idx == menu.selected_idx;
                let hovered = card_geo
                    .iter()
                    .find(|(SpeciesCardBtn(i), _, _)| *i == idx)
                    .is_some_and(|(_, cn, at)| cn.size.y > 0.0 && node_hovered(cursor, cn, at));
                set_bg(
                    bgs,
                    row_e,
                    if selected {
                        Color::srgba_u8(232, 198, 124, 28)
                    } else if hovered {
                        Color::srgba_u8(42, 54, 74, 140)
                    } else {
                        Color::NONE
                    },
                );
                set_bg(bgs, bar_e, if selected { COL_GOLD } else { Color::NONE });
                set_text(texts, name_e, &species_label(sp));
                set_tc(text_colors, name_e, if selected { COL_PARCHMENT } else if hovered { text_col } else { COL_MUTED });
                if let Ok(mut img) = img_nodes.get_mut(icon_e) {
                    if let Some(h) = fonts.icon(species_icon_name(sp)) {
                        img.image = h;
                    }
                    img.color = if selected { COL_TITLE } else { COL_MUTED };
                }
            }
            None => set_disp(nodes, row_e, Display::None),
        }
    }

    let sel_sp = menu.selected_species().to_string();
    let (l1, l2) = species_profile(&sel_sp);
    set_text(texts, handles.bio_line1, l1);
    set_text(texts, handles.bio_line2, l2);
    set_text(texts, handles.stage_title, &species_label(&sel_sp).to_ascii_uppercase());
    set_text(texts, handles.stage_meta, &species_meta_line(&sel_sp));
    if let Ok(mut img) = img_nodes.get_mut(handles.stage_icon) {
        if let Some(h) = fonts.icon(species_icon_name(&sel_sp)) {
            img.image = h;
        }
        img.color = COL_TITLE;
    }

    let play_hover = can_play
        && btn_geo
            .iter()
            .find(|(b, _, _)| **b == MenuBtn::Play)
            .is_some_and(|(_, cn, at)| cn.size.y > 0.0 && node_hovered(cursor, cn, at));
    set_bg(
        bgs,
        handles.play_btn,
        if !can_play {
            Color::srgba_u8(28, 36, 48, 170)
        } else if play_hover {
            Color::srgb_u8(252, 244, 226)
        } else {
            Color::srgb_u8(240, 232, 214)
        },
    );
    set_tc(text_colors, handles.play_label, if can_play { COL_DARK_INK } else { COL_MUTED });

    for &(btn, e) in &[
        (MenuBtn::Search, handles.search_btn),
        (MenuBtn::RandomName, handles.random_btn),
        (MenuBtn::BackToThreshold, handles.back_threshold_btn),
    ] {
        let hovered = btn_geo
            .iter()
            .find(|(b, _, _)| **b == btn)
            .is_some_and(|(_, cn, at)| cn.size.y > 0.0 && node_hovered(cursor, cn, at));
        set_bg(
            bgs,
            e,
            if hovered {
                Color::srgb_u8(d.button_hover[0], d.button_hover[1], d.button_hover[2])
            } else {
                Color::srgb_u8(d.button[0], d.button[1], d.button[2])
            },
        );
        set_bc(borders, e, if hovered { focus_col } else { border_col });
    }
    let back_t_hover = btn_geo
        .iter()
        .find(|(b, _, _)| **b == MenuBtn::BackToTerritory)
        .is_some_and(|(_, cn, at)| cn.size.y > 0.0 && node_hovered(cursor, cn, at));
    set_tc(text_colors, handles.back_territory_label, if back_t_hover { COL_PARCHMENT } else { COL_MUTED });
}
