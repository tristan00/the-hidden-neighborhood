use super::*;
use super::spawn::suspicion_arc_image;
    use std::path::PathBuf;

    #[test]
    fn identity_formatting_handles_default_and_custom_names() {
        assert_eq!(format_player_identity("Bandit", "raccoon"), "Bandit · Raccoon");
        assert_eq!(format_player_identity("you", "red_fox"), "Red fox");
        assert_eq!(format_player_identity("", "eurasian_badger"), "Eurasian badger");
        assert_eq!(format_player_identity("Raccoon", "raccoon"), "Raccoon");
    }

    #[test]
    fn tactical_band_keybinds_are_registered_and_conflict_free() {
        map::defs::init(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let defs = Defs::load().expect("defs");
        let s = Settings::defaults(&defs).expect("settings");
        for act in [
            "party_all",
            "party_heavy",
            "party_agile",
            "party_follow",
            "party_advance",
            "party_move_here",
            "party_formation",
            "party_stance",
            "party_menu",
        ] {
            assert!(s.keys.contains_key(act), "missing keybind {act}");
            assert!(s.conflicts(act).is_empty(), "keybind conflict on {act}: {:?}", s.conflicts(act));
        }
        let help = crate::ui::hud::help_text(&s, true, true);
        assert!(help.contains("PARTY COMMANDS"));
        let help_wild = crate::ui::hud::help_text(&s, true, false);
        assert!(!help_wild.contains("PARTY COMMANDS"));
    }

    #[test]
    fn discovery_gating_hides_undiscovered_kingdoms_and_accepts_favor_accent() {
        map::defs::init(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let mut layer = map::game::GameLayer::default();
        layer.kingdoms.push(map::game::Kingdom { name: "Oak Hollow".into(), members: 3, ..Default::default() });
        layer.kingdoms.push(map::game::Kingdom { name: "Brickyard".into(), members: 3, ..Default::default() });
        let spec = sim::Spec {
            start: "2026-06-15 12:00:00".into(),
            seed: 101,
            bare: true,
            player: Some(sim::world::Spawn {
                kind: "raccoon".into(),
                at: [0.0, 0.0],
                age: 3.0,
                name: "you".into(),
                goal: None,
                gait: None,
            }),
            ..sim::Spec::default()
        };
        let mut s = sim::Sim::new(map::schema::Map::default(), layer, spec).expect("sim");
        assert!(ordered_known_kingdoms(&s).is_empty());
        assert!(s.discover_kingdom(1));
        assert_eq!(ordered_known_kingdoms(&s), vec![1]);
        assert_eq!(action_accent("use", &sim::act::Command::AcceptQuest(7), "Help Dark Elm find food"), COL_OK);
        assert_eq!(crate::play::actions::prompt_icon(&sim::act::Command::ClaimDen), "den");
        assert_eq!(crate::play::actions::prompt_icon(&sim::act::Command::Drink), "thirst");
        let arc = suspicion_arc_image(48);
        let abytes = arc.data.as_ref().expect("arc pixels");
        assert_eq!(abytes.len(), 48 * 48 * 4);
        assert!(abytes.chunks_exact(4).any(|px| px[3] > 180));
        assert_eq!(abytes[3], 0);
    }

    #[test]
    fn focus_rows_never_overlap_when_projected_together() {
        let raw = [[200.0, 120.0], [202.0, 152.0], [200.0, 120.0], [201.0, 130.0]];
        let placed = super::update::stack_action_rows(&raw, 165.0, 36.0, 46.0, 600.0);
        for i in 0..placed.len() {
            for j in (i + 1)..placed.len() {
                let dx = (placed[i][0] - placed[j][0]).abs();
                let dy = (placed[i][1] - placed[j][1]).abs();
                assert!(dx >= 165.0 || dy >= 36.0, "rows {i} and {j} overlap: {:?} vs {:?}", placed[i], placed[j]);
            }
        }
    }

    #[test]
    fn scent_classes_read_as_clearly_different_hues() {
        map::defs::init(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let defs = Defs::load().expect("defs");
        let hue = |c: [u8; 3]| {
            let [r, g, b] = c.map(|v| v as f32 / 255.0);
            let (max, min) = (r.max(g).max(b), r.min(g).min(b));
            let span = (max - min).max(1e-6);
            let h = if max == r { ((g - b) / span).rem_euclid(6.0) } else if max == g { (b - r) / span + 2.0 } else { (r - g) / span + 4.0 };
            h * 60.0
        };
        let all = super::cues::Scent::ALL;
        for (i, a) in all.iter().enumerate() {
            for b in &all[i + 1..] {
                let d = (hue(a.rgb(&defs.play)) - hue(b.rgb(&defs.play))).abs();
                let d = d.min(360.0 - d);
                assert!(d >= 40.0, "{a:?} and {b:?} scents are only {d:.0} degrees apart");
            }
        }
    }
