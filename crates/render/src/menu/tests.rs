use super::*;
use super::species::{is_excluded_species, push_wild, species_icon_name};
use super::update::{collect_typed_text, edit_text_field};
use crate::ui::settings::Settings;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::input::ButtonState;

    #[test]
    fn stale_map_with_a_save_is_preserved_when_starting_a_new_game() {
        let root = std::env::temp_dir().join(format!("hk_saved_map_{}", std::process::id()));
        let resolve = || build_dir(&root, "maps", 48.964006, 2.363694, 250.0, "Pierrefitte");
        let (old, ready) = resolve();
        assert!(!ready);
        let saves = old.join("saves");
        std::fs::create_dir_all(&saves).unwrap();
        let slot = sim::replay::log::slot(&saves, "first");
        std::fs::write(&slot, b"existing save").unwrap();
        let (new, ready) = resolve();
        assert!(!ready);
        assert_ne!(old, new);
        assert_eq!(std::fs::read(&slot).unwrap(), b"existing save");
        std::fs::remove_file(slot).unwrap();
        for dir in [saves, old, root.join("maps"), root] {
            std::fs::remove_dir(dir).unwrap();
        }
    }

    #[test]
    fn local_wildlife_never_includes_person_or_pets_and_varies_by_continent() {
        map::defs::init(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));

        let na = local_wildlife(40.71, -74.0, None);
        assert!(!na.is_empty());
        assert!(!na.iter().any(|s| matches!(s.as_str(), "person" | "cat" | "dog" | "feral_pigeon" | "house_sparrow" | "carrion_crow")));
        assert!(na.contains(&"raccoon".to_string()));
        assert_eq!(na[0], "raccoon");

        let eu = local_wildlife(51.51, -0.13, None);
        assert!(!eu.is_empty());
        assert!(!eu.iter().any(|s| matches!(s.as_str(), "person" | "cat" | "dog" | "feral_pigeon" | "house_sparrow" | "carrion_crow")));
        assert!(eu.contains(&"red_fox".to_string()));
        assert!(!eu.contains(&"raccoon".to_string()));
        assert_eq!(eu[0], "red_fox");

        let au = local_wildlife(-33.87, 151.21, None);
        assert!(!au.is_empty());
        assert!(!au.iter().any(|s| matches!(s.as_str(), "person" | "cat" | "dog" | "feral_pigeon" | "house_sparrow" | "carrion_crow")));
        assert!(au.contains(&"brushtail_possum".to_string()));
        assert!(!au.contains(&"raccoon".to_string()));
        assert_eq!(au[0], "brushtail_possum");

        for (lat, lon) in [(48.94455, 2.34099), (45.5593, -122.6423), (35.6073, 140.1063), (59.4234, 24.8045), (-33.8895, 151.2095)] {
            for sp in local_wildlife(lat, lon, None) {
                assert!(!is_excluded_species(&sp), "excluded species {sp} leaked at {lat},{lon}");
                assert!(species_icon_name(&sp).starts_with("species_"));
            }
        }

        let mut merged = Vec::new();
        for raw in ["person", "cat", "dog", "feral_pigeon", "house_sparrow", "carrion_crow", "fox", "raccoon", "red_fox"] {
            push_wild(&mut merged, raw);
        }
        assert_eq!(merged, vec!["red_fox".to_string(), "raccoon".to_string()]);
    }

    #[test]
    fn app_state_transitions_and_default_state() {
        assert_eq!(AppState::default(), AppState::Menu);
        let mut app = App::new();
        app.add_plugins(bevy::state::app::StatesPlugin);
        app.init_state::<AppState>();
        app.update();
        assert_eq!(*app.world().resource::<State<AppState>>().get(), AppState::Menu);

        app.world_mut().resource_mut::<NextState<AppState>>().set(AppState::Building);
        app.update();
        assert_eq!(*app.world().resource::<State<AppState>>().get(), AppState::Building);

        app.world_mut().resource_mut::<NextState<AppState>>().set(AppState::LoadingWorld);
        app.update();
        assert_eq!(*app.world().resource::<State<AppState>>().get(), AppState::LoadingWorld);

        app.world_mut().resource_mut::<NextState<AppState>>().set(AppState::Playing);
        app.update();
        assert_eq!(*app.world().resource::<State<AppState>>().get(), AppState::Playing);

        app.world_mut().resource_mut::<NextState<AppState>>().set(AppState::Menu);
        app.update();
        assert_eq!(*app.world().resource::<State<AppState>>().get(), AppState::Menu);
    }

    #[test]
    fn menu_layout_pins_all_three_screens_inside_1280x720() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let menu_def = crate::menu::def::load().expect("menu def");
        let defs = crate::defs::Defs::load().expect("defs");
        let settings = Settings::defaults(&defs).expect("settings");

        let mut app = App::new();
        app.add_plugins(
            DefaultPlugins
                .set(bevy::window::WindowPlugin {
                    primary_window: None,
                    exit_condition: bevy::window::ExitCondition::DontExit,
                    ..default()
                })
                .disable::<bevy::winit::WinitPlugin>()
                .disable::<bevy::audio::AudioPlugin>()
                .disable::<bevy::log::LogPlugin>(),
        );
        app.insert_resource(AssetRoot(root.clone()));
        app.init_state::<AppState>();
        app.insert_resource(defs);
        app.insert_resource(settings);
        crate::ui::init_fonts(&mut app);
        app.insert_resource(MenuAssets {
            title_backdrop: Handle::default(),
            territory_backdrop: Handle::default(),
        });
        let mut ms = MenuState::new(root.clone(), &menu_def);
        ms.species = vec![
            "raccoon",
            "red_fox",
            "grey_squirrel",
            "virginia_opossum",
            "striped_skunk",
            "fox_squirrel",
            "brown_rat",
            "eurasian_badger",
            "stone_marten",
            "european_hedgehog",
        ]
        .into_iter()
        .map(str::to_string)
        .collect();
        ms.screen = MenuScreen::Territory;
        app.insert_resource(picker::TileImages {
            fetcher: tiles::Fetcher::new(&menu_def, &root),
            images: Default::default(),
            shown: vec![],
            grid: Handle::default(),
        });
        app.insert_resource(menu_def);
        app.insert_resource(ms);
        let mut img = Image::new_target_texture(1280, 720, bevy::render::render_resource::TextureFormat::Rgba8UnormSrgb, None);
        img.texture_descriptor.usage |= bevy::render::render_resource::TextureUsages::COPY_SRC;
        let h = app.world_mut().resource_mut::<Assets<Image>>().add(img);
        app.world_mut().spawn((Camera2d, IsDefaultUiCamera, bevy::camera::RenderTarget::Image(h.into())));
        app.add_systems(OnEnter(AppState::Menu), enter_menu);
        app.add_systems(Update, (update_menu, picker::update).chain().run_if(in_state(AppState::Menu)));
        app.finish();
        app.cleanup();

        app.update();
        app.update();

        {
            let world = app.world_mut();
            let mut to_w_rect: Option<(f32, f32)> = None;
            for (btn, cn, at) in world.query::<(&MenuBtn, &ComputedNode, &UiGlobalTransform)>().iter(world) {
                if *btn == MenuBtn::ToWildlife {
                    to_w_rect = Some((cn.size.y, at.translation.y + cn.size.y * 0.5));
                }
            }
            let (h, bottom) = to_w_rect.expect("ToWildlife layout");
            assert!(h > 20.0 && bottom <= 720.0, "ToWildlife clipped: h={h}, bottom={bottom}");

            let mut scale_bottom: Option<f32> = None;
            for (cn, at) in world.query_filtered::<(&ComputedNode, &UiGlobalTransform), With<picker::ScaleBar>>().iter(world) {
                scale_bottom = Some(at.translation.y + cn.size.y * 0.5);
            }
            let sb = scale_bottom.expect("ScaleBar layout");
            assert!(sb <= 720.0, "ScaleBar clipped off 720p bottom: bottom={sb}");
        }

        app.world_mut().resource_mut::<MenuState>().screen = MenuScreen::Wildlife;
        app.update();
        app.update();

        {
            let world = app.world_mut();
            let mut play_rect: Option<(f32, f32)> = None;
            for (btn, cn, at) in world.query::<(&MenuBtn, &ComputedNode, &UiGlobalTransform)>().iter(world) {
                if *btn == MenuBtn::Play {
                    play_rect = Some((cn.size.y, at.translation.y + cn.size.y * 0.5));
                }
            }
            let (play_h, play_bottom) = play_rect.expect("Play button layout");
            assert!(play_h > 20.0 && play_bottom <= 720.0, "Play button clipped: h={play_h}, bottom={play_bottom}");

            let mut scroll_dims: Option<(f32, f32)> = None;
            for (cn, _) in world.query_filtered::<(&ComputedNode, &UiGlobalTransform), With<SpeciesScroll>>().iter(world) {
                scroll_dims = Some((cn.size.y, cn.content_size.y));
            }
            let (scroll_h, content_h) = scroll_dims.expect("SpeciesScroll layout");
            assert!(scroll_h > 100.0 && scroll_h < content_h, "SpeciesScroll should constrain and scroll 10 cards: size={scroll_h}, content={content_h}");
        }
    }

    #[test]
    fn unicode_diacritics_and_ctrl_a_edit_text_field() {
        let keys = vec![
            KeyboardInput {
                key_code: KeyCode::KeyT,
                logical_key: Key::Character("T".into()),
                state: ButtonState::Pressed,
                text: Some("T".into()),
                repeat: false,
                window: Entity::PLACEHOLDER,
            },
            KeyboardInput {
                key_code: KeyCode::KeyO,
                logical_key: Key::Character("õ".into()),
                state: ButtonState::Pressed,
                text: Some("õ".into()),
                repeat: false,
                window: Entity::PLACEHOLDER,
            },
        ];
        let ime = vec![Ime::Commit { window: Entity::PLACEHOLDER, value: "nismäe üé".into() }];
        let (text_in, back) = collect_typed_text(&keys, &ime, false);
        assert_eq!(text_in, "Tõnismäe üé");
        assert_eq!(back, 0);

        let mut field = String::new();
        let mut sel = false;
        let mut clip = String::new();
        edit_text_field(&mut field, &mut sel, &mut clip, 120, &text_in, back, false, false, false, false, false);
        assert_eq!(field, "Tõnismäe üé");

        edit_text_field(&mut field, &mut sel, &mut clip, 120, "", 0, true, true, false, false, false);
        assert!(sel);
        edit_text_field(&mut field, &mut sel, &mut clip, 120, "", 0, true, false, true, false, false);
        assert_eq!(clip, "Tõnismäe üé");

        edit_text_field(&mut field, &mut sel, &mut clip, 120, "ä", 0, false, false, false, false, false);
        assert_eq!(field, "ä");
        assert!(!sel);

        edit_text_field(&mut field, &mut sel, &mut clip, 120, "", 0, true, true, false, false, false);
        edit_text_field(&mut field, &mut sel, &mut clip, 120, "", 1, false, false, false, false, false);
        assert_eq!(field, "");

        edit_text_field(&mut field, &mut sel, &mut clip, 120, "", 0, true, false, false, true, false);
        assert_eq!(field, "Tõnismäe üé");
    }

    #[test]
    fn place_labels_preserve_street_number_before_comma() {
        let raw = "19, Via Rocca, Centro, Torino, Piemonte, 10123, Italia";
        assert_eq!(short_place_label(raw), "19 Via Rocca, Centro, Italia");
        let (head, sub) = place_head_and_sub(raw);
        assert_eq!(head, "19 Via Rocca");
        assert_eq!(sub, "Centro, Italia");

        let (c_head, c_sub) = place_head_and_sub("48.945, 2.341");
        assert_eq!(c_head, "48.945, 2.341");
        assert_eq!(c_sub, "Selected Neighbourhood");
    }

    #[test]
    fn wildlife_menu_preview_switches_species_model_key_on_selection() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let menu_def = crate::menu::def::load().expect("menu def");
        let defs = crate::defs::Defs::load().expect("defs");
        let mut app = App::new();
        app.add_plugins(
            DefaultPlugins
                .set(bevy::window::WindowPlugin {
                    primary_window: None,
                    exit_condition: bevy::window::ExitCondition::DontExit,
                    ..default()
                })
                .disable::<bevy::winit::WinitPlugin>()
                .disable::<bevy::audio::AudioPlugin>()
                .disable::<bevy::log::LogPlugin>(),
        );
        app.insert_resource(AssetRoot(root.clone()));
        app.init_state::<AppState>();
        app.insert_resource(ModelLibrary::new(root.clone()));
        app.insert_resource(defs);
        app.init_asset::<WorldMat>();
        app.init_asset::<SkinnedMeshInverseBindposes>();
        crate::ui::init_fonts(&mut app);
        app.insert_resource(MenuAssets {
            title_backdrop: Handle::default(),
            territory_backdrop: Handle::default(),
        });
        let mut ms = MenuState::new(root.clone(), &menu_def);
        ms.species = vec!["red_fox".into(), "stone_marten".into()];
        ms.selected_idx = 0;
        ms.screen = MenuScreen::Wildlife;
        app.insert_resource(picker::TileImages {
            fetcher: tiles::Fetcher::new(&menu_def, &root),
            images: Default::default(),
            shown: vec![],
            grid: Handle::default(),
        });
        app.insert_resource(menu_def);
        app.insert_resource(ms);
        app.add_systems(OnEnter(AppState::Menu), enter_menu);
        app.add_systems(Update, sync_wildlife_preview.run_if(in_state(AppState::Menu)));
        app.finish();
        app.cleanup();

        app.update();
        {
            let prev = app.world().resource::<WildlifePreview>();
            assert_eq!(prev.species, "red_fox");
            assert_eq!(prev.model_key, "figures/red_fox");
            assert!(prev.root.is_some());
            assert!(prev.model.is_some());
        }

        app.world_mut().resource_mut::<MenuState>().selected_idx = 1;
        app.update();
        {
            let prev = app.world().resource::<WildlifePreview>();
            assert_eq!(prev.species, "stone_marten");
            assert_eq!(prev.model_key, "figures/stone_marten");
            assert!(prev.root.is_some());
            assert!(prev.model.is_some());
        }
    }
