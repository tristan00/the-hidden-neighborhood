use super::MapData;
use crate::core::hash::Hasher;

fn opt_code<T: Copy>(h: &mut Hasher, v: Option<T>, f: impl FnOnce(T) -> u8) {
    h.write_u8(v.map_or(0, |x| f(x) + 1));
}

fn hash_roof(h: &mut Hasher, r: &super::Roof) {
    h.write_hash(&((r.shape as u8, r.rise_m, r.ridge_dir), (r.source as u8, r.colour, r.levels)));
    opt_code(h, r.material, |v| v as u8);
}

impl MapData {
    pub fn content_hash(&self) -> u64 {
        let mut h = Hasher::new();
        h.write_hash(&(&self.name, &self.region, &self.country));
        h.write_hash(&(self.kerb_m, self.lat_lon, &self.attribution));
        h.write_hash(&(self.width, self.height, self.spawn));
        h.write_opt(self.terrain.as_ref(), |h, t| {
            h.write_hash(&(t.width, t.height, t.spacing_m));
            h.write_hash(&(t.origin, t.reference_m));
            h.write_slice(&t.elevations_m, |h, z| h.write_f32(z.unwrap_or(f32::NAN)));
        });
        h.write_slice(&self.buildings, |h, b| {
            h.write_hash(&[b.kind as u8, b.wall as u8, b.wall_source as u8, b.kind_source as u8]);
            h.write_hash(&(&b.wall_colour, b.entrance, b.ground_elevation_m));
            h.write_hash(&[b.height, b.base_m, b.storeys]);
            for faces in [&b.roof_faces, &b.roof_completion] {
                h.write_slice(faces, |h, f| h.write_hash(&f.vertices));
            }
            h.write_hash(&b.year);
            hash_roof(h, &b.roof);
            opt_code(h, b.style, |v| v as u8);
            h.write_hash(&(b.basement, &b.purpose, b.units));
            h.write_hash(&(b.solar, b.frame.map(|f| f as u8)));
            h.write_hash(&(&b.footprint, &b.holes, &b.secondary_entrances));
            h.write_slice(&b.parts, |h, p| {
                h.write_hash(&[p.storeys, p.base_m, p.top_m]);
                hash_roof(h, &p.roof);
                opt_code(h, p.wall, |v| v as u8);
                h.write_hash(&(p.wall_colour, &p.outline));
            });
        });
        for ways in [&self.roads, &self.paths, &self.alleys, &self.railways] {
            h.write_slice(ways, |h, w| {
                h.write_hash(&[w.width, w.turn_start_m, w.turn_end_m]);
                for e in &w.edges {
                    h.write_hash(&[e.kerb_m, e.verge_m, e.walk_m]);
                }
                h.write_hash(&((w.drawn, w.steps), (w.width_modelled, w.sidewalk_modelled)));
                opt_code(h, w.class, |v| v as u8);
                opt_code(h, w.surface, |v| v as u8);
                opt_code(h, w.sidewalk_surface, |v| v as u8);
                opt_code(h, w.oneway, |v| v as u8);
                opt_code(h, w.center_marking, |v| v as u8);
                opt_code(h, w.cycle_lane_sides, |v| v as u8);
                opt_code(h, w.parking_left, |v| v as u8);
                opt_code(h, w.parking_right, |v| v as u8);
                opt_code(h, w.smoothness, |v| v as u8);
                opt_code(h, w.foot_access, |v| v as u8);
                h.write_hash(&(w.lanes, w.speed_limit_kph, (w.handrail, w.aadt)));
                h.write_hash(&(w.unlit, w.unpaved, w.lit));
                h.write_hash(&(&w.name, w.bridge, w.deck_elevation_m));
                h.write_hash(&w.points);
            });
        }
        h.write_slice(&self.areas, |h, a| {
            h.write_hash(&(a.kind as u8, &a.polygon, &a.holes));
            opt_code(h, a.surface, |v| v as u8);
            opt_code(h, a.leaf_type, |v| v as u8);
            h.write_hash(&(&a.sport, &a.name, a.height_m));
            h.write_hash(&(a.capacity, a.modelled));
        });
        h.write_slice(&self.fences, |h, f| {
            h.write_hash(&[f.height, f.top_width_cm, f.see_through_cm]);
            h.write_hash(&(f.material as u8, f.colour, &f.points));
            opt_code(h, f.form, |v| v as u8);
            h.write_opt(f.base, |h, b| h.write_hash(&(b.height_m, b.material as u8, b.colour)));
        });
        h.write_slice(&self.props, |h, p| h.write_hash(&(p.kind.code(), p.pos)));
        h.write_slice(&self.fixture_details, |h, f| {
            h.write_hash(&(f.prop, f.height_m, f.speed_limit_kph));
            h.write_hash(&(&f.model, &f.text, f.colour));
            h.write_hash(&(f.size, f.facing));
            opt_code(h, f.crossing.and_then(|c| c.markings), |m| m as u8);
        });
        h.write_slice(&self.things, |h, t| {
            h.write_hash(&(t.kind as u8, t.pos, t.facing));
            h.write_hash(&([t.radius_m, t.height_m], t.seeds, t.growing as u8));
            h.write_hash(&(t.look, t.property, (t.from_prop, t.from_yard)));
        });
        h.write_slice(&self.openings, |h, o| {
            h.write_hash(&(o.fence, [o.s0, o.s1, o.bottom_cm, o.top_cm], (o.kind as u8, o.source as u8)));
        });
        h.write_slice(&self.drainpipes, |h, d| {
            h.write_hash(&(d.pos, d.building, ([d.top_m, d.diameter_cm], d.material as u8)));
        });
        h.write_slice(&self.trees, |h, t| {
            h.write_hash(&(t.prop, [t.height_m, t.trunk_radius_m, t.crown_radius_m, t.lowest_branch_m], (t.palm, t.nest)));
            h.write_hash(&t.hollow_m);
            opt_code(h, t.leaf_type, |v| v as u8);
            opt_code(h, t.leaf_cycle, |v| v as u8);
            opt_code(h, t.genus, |v| v as u8);
            h.write_hash(&t.species);
        });
        h.write_slice(&self.roof_links, |h, r| {
            h.write_hash(&((r.a, r.b), (r.from, r.to), [r.gap_m, r.dz]));
        });
        h.write_slice(&self.lots, |h, l| {
            h.write_hash(&(l.storeys, l.year_built, (l.residential, &l.outline)));
        });
        h.write_slice(&self.yard_objects, |h, y| {
            h.write_hash(&((y.kind as u8, y.source as u8), y.height_m, (y.colour, &y.outline)));
            opt_code(h, y.surface, |v| v as u8);
        });
        h.write_slice(&self.stores, |h, st| {
            h.write_hash(&(st.building, (&st.name, &st.brand, &st.brand_wikidata), (&st.brand_colour, &st.secondary_colour)));
            h.write_hash(&(&st.cuisine, st.entrance, (st.drive_through, st.outdoor_seating, st.takeaway)));
            h.write_hash(&(st.category as u8, st.hours_known, st.source as u8));
            h.write_hash(&st.hours.days[..]);
        });
        h.write_slice(&self.interiors, |h, it| {
            h.write_u32(it.building);
            h.write_slice(&it.levels, |h, l| h.write_hash(&(l.kind as u8, l.floor_z, l.ceiling_z)));
            h.write_slice(&it.rooms, |h, r| h.write_hash(&(r.level, r.kind as u8, &r.outline)));
            h.write_slice(&it.walls, |h, w| h.write_hash(&(w.level, w.a, w.b)));
            h.write_slice(&it.passages, |h, p| {
                h.write_hash(&(p.kind as u8, (p.a, p.b), [p.half_width_m, p.bottom_z, p.rise_m, p.headroom_m, p.gap_w_cm, p.gap_h_cm]));
            });
            h.write_slice(&it.furniture, |h, f| h.write_hash(&((f.kind as u8, f.level), (f.centre, f.along, f.half))));
            h.write_slice(&it.stashes, |h, s| h.write_hash(&((s.kind as u8, s.level), s.pos, s.z)));
            h.write_slice(&it.windows, |h, w| h.write_hash(&(w.level, (w.a, w.b), [w.sill_z, w.top_z])));
        });
        h.write_hash(&(&self.sign_names, &self.prop_facing, &self.walls));
        h.write_slice(&self.crossings, |h, c| {
            h.write_hash(&((c.at, c.along), c.width, (c.signals, c.island, c.tactile)));
            opt_code(h, c.marks, |m| m as u8);
            opt_code(h, c.kerb, |k| k as u8);
        });
        h.write_slice(&self.wall_styles, |h, ws| {
            h.write_hash(&(ws.wall, ws.height_m, ws.colour));
            opt_code(h, ws.material, |m| m as u8);
        });
        h.write_slice(&self.wires, |h, w| {
            h.write_hash(&(w.kind as u8, w.service_drop, w.height_m));
            h.write_hash(&(&w.heights_m, &w.points));
        });
        h.write_slice(&self.kerbs, |h, k| {
            opt_code(h, k.kind, |v| v as u8);
            h.write_hash(&k.points);
        });
        h.write_slice(&self.drain_nodes, |h, n| {
            h.write_hash(&((n.kind.code(), n.recorded), (n.pos, n.facing), [n.surface_z, n.invert_z, n.radius_m, n.aperture_w_cm, n.aperture_h_cm]));
        });
        h.write_slice(&self.drain_pipes, |h, p| {
            h.write_hash(&(p.kind.code(), (p.from, p.to), [p.radius_m, p.from_z, p.to_z]));
        });
        h.write_slice(&self.underpasses, |h, u| {
            h.write_hash(&((u.a, u.b), [u.half_width_m, u.floor_a_z, u.floor_b_z, u.clear_h_m]));
        });
        h.write_slice(&self.marks, |h, k| h.write_hash(&(k.a, k.b, k.width)));
        h.write_opt(self.demographics.as_ref(), |h, d| {
            h.write_hash(&(&d.source, d.size, d.mean_size));
            h.write_hash(&(d.children, d.senior, (d.no_car, d.second_car)));
            h.write_hash(&(d.owner_share, d.median_year_built, d.single_family_share));
        });
        h.write_opt(self.climate.as_ref(), |h, c| {
            h.write_hash(&(&c.source, [c.mean_temp_c, c.min_temp_c, c.max_temp_c, c.precip_mm_yr, c.humidity_pct], (c.frost_months, c.arid)));
        });
        h.write_opt(self.ecology.as_ref(), |h, e| {
            h.write_hash(&(&e.source, e.palm_share, e.evergreen_share));
            h.write_slice(&e.tree_genera, |h, (g, w)| h.write_hash(&(*g as u8, *w)));
            h.write_slice(&e.wildlife, |h, (s, c)| h.write_hash(&(s, *c)));
        });
        h.write_slice(&self.transit, |h, t| {
            h.write_hash(&(&t.name, (t.mode as u8, t.headway_min), &t.stops));
        });
        h.write_opt(self.civic.as_ref(), |h, c| h.write_hash(&(&c.source, c.waste_day)));
        h.finish()
    }
}
