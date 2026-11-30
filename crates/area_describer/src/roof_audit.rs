use std::path::Path;

pub fn canopy(lat: f64, lon: f64, size: f64, cache: &Path) -> Result<String, String> {
    let gathered = crate::gather::gather(lat, lon, size, cache, &mut |_, _| ());
    let observed = crate::observe(lat, lon, size, &gathered.sources()).map_err(|e| e.to_string())?;
    let photo = gathered.aerial.as_ref().ok_or("no imagery")?;
    let cloud = gathered.lidar.as_ref().ok_or("no elevation observations")?;
    let mut cloud = cloud.clone();
    let grid = crate::lidar::Grids::new(&cloud);
    let footprints: Vec<_> = observed.scene.buildings.iter().map(|b| b.footprint.as_slice()).collect();
    let shift = crate::lidar::registration(&grid, &footprints, 3.0);
    cloud.translate(crate::scene::Vec2::new(-shift.x, -shift.y));
    let grid = crate::lidar::Grids::new(&cloud);
    let ndsm = crate::models::Ndsm::of(&cloud, &observed.scene);
    let registered = crate::detect::register(photo, &observed.scene).0;
    let (n, planes) = crate::planes::input(&observed.scene, Some(&registered), Some(&ndsm));
    let ground = crate::ground::classify(n, &planes);
    let detected = crate::detect::detect(photo, &observed.scene, ground.as_ref(), gathered.cover.as_ref());
    let mut rows = Vec::new();
    for row in 0..8 {
        for col in 0..8 {
            let p = crate::scene::Vec2::new((col as f32 + 0.5) * size as f32 / 8.0, (7.5 - row as f32) * size as f32 / 8.0);
            let Some(c) = grid.cell_of(p.x, p.y) else { continue };
            let image_cover = detected.trees.iter().any(|(q, r)| (q.x - p.x).hypot(q.y - p.y) <= *r);
            let final_cover = observed.crowns.iter().any(|(q, r, _)| (q.x - p.x).hypot(q.y - p.y) <= *r);
            let building = footprints.iter().any(|fp| area::geom::point_in_polygon(p, fp));
            rows.push(format!("{{\"id\":{},\"x\":{},\"y\":{},\"height\":{:.3},\"vegetation\":{},\"raster_building\":{},\"mapped_building\":{},\"image_class\":\"{:?}\",\"image_crown\":{},\"final_crown\":{}}}", row * 8 + col + 1, p.x, p.y, grid.ndsm[c], grid.veg[c], grid.building[c], building, detected.classes.class_at(p), image_cover, final_cover));
        }
    }
    let image_crowns = detected.trees.iter().map(|(p, r)| format!("[{},{},{}]", p.x, p.y, r)).collect::<Vec<_>>().join(",");
    let final_crowns = observed.crowns.iter().map(|(p, r, h)| format!("[{},{},{},{}]", p.x, p.y, r, h)).collect::<Vec<_>>().join(",");
    Ok(format!("{{\"scope\":\"Fixed grid diagnostic; source classification and crown coverage, not ground-truth labels\",\"points\":[{}],\"image_crowns\":[{image_crowns}],\"final_crowns\":[{final_crowns}]}}", rows.join(",")))
}

pub fn audit(lat: f64, lon: f64, size: f64, cache: &Path) -> Result<String, String> {
    let gathered = crate::gather::gather(lat, lon, size, cache, &mut |_, _| ());
    let cloud = gathered.lidar.as_ref().ok_or("no elevation observations")?;
    let reference = gathered.lod2.is_some();
    let observed = if reference { None } else { Some(crate::observe(lat, lon, size, &gathered.sources()).map_err(|e| e.to_string())?) };
    let models = gathered.lod2.as_deref().unwrap_or_else(|| &observed.as_ref().unwrap().scene.buildings);
    let grid = crate::lidar::Grids::new(cloud);
    let mut rows = Vec::new();
    for (i, model) in models.iter().enumerate() {
        if reference && model.roof_faces.is_empty() || area::geom::signed_area(&model.footprint).abs() < 30.0 { continue; }
        let Some(fit) = crate::lidar::roof_of(cloud, &grid, &model.footprint) else { continue };
        let local: Vec<_> = model.footprint.iter().map(|p| crate::scene::Vec2::new(p.x - fit.centre.x, p.y - fit.centre.y)).collect();
        let built = crate::roof_faces::build(&fit.cloud, &local).unwrap_or_default();
        let (lo, hi) = crate::scene::bbox(&model.footprint);
        let top = |faces: &[area::RoofFace], p: crate::scene::Vec2| faces.iter().filter_map(|f| f.height_at(p)).max_by(f32::total_cmp);
        let mut gaps: Vec<f32> = (0..((hi.x - lo.x) * (hi.y - lo.y) * 4.0) as usize).filter_map(|k| {
            let w = ((hi.x - lo.x) * 2.0).max(1.0) as usize;
            let p = crate::scene::Vec2::new(lo.x + (k % w) as f32 * 0.5, lo.y + (k / w) as f32 * 0.5);
            Some(top(&built, crate::scene::Vec2::new(p.x - fit.centre.x, p.y - fit.centre.y))? - top(&model.roof_faces, p)?)
        }).collect();
        gaps.sort_by(f32::total_cmp);
        let mid = gaps.get(gaps.len() / 2).copied().unwrap_or(f32::NAN);
        let near = gaps.iter().filter(|g| (**g - mid).abs() < 0.3).count() as f32 / gaps.len().max(1) as f32;
        let count = |faces: &[area::RoofFace]| faces.iter().filter(|f| f.plane().is_some()).count();
        let number = |n: f32| if n.is_finite() { format!("{n:.4}") } else { "null".into() };
        let planes = fit.planes.iter().map(|p| format!("{{\"share\":{},\"slope_deg\":{},\"azimuth_deg\":{},\"coefficients\":{:?}}}", p.share, p.slope_deg, p.azimuth_deg, p.coefficients)).collect::<Vec<_>>().join(",");
        rows.push(format!("{{\"model\":{i},\"faces\":[{},{}],\"near\":{},\"offset\":{},\"reference_ground\":{},\"predicted_ground\":{},\"reference_eave\":{},\"reference_ridge\":{},\"predicted_eave\":{},\"predicted_ridge\":{},\"reference_shape\":\"{:?}\",\"predicted_shape\":\"{:?}\",\"mask_cover\":{},\"plane_envelope\":{},\"boundary_support\":{},\"eave_support\":{},\"points\":{},\"planes\":[{planes}]}}", count(&model.roof_faces), count(&built), number(near), number(mid), number(model.ground_elevation_m.unwrap_or(f32::NAN)), number(fit.ground_z), number(model.height), number(model.observed_ridge_m.unwrap_or(model.height + model.roof.rise_m)), number(fit.eave_m), number(fit.ridge_m), model.roof.shape, fit.shape, number(fit.mask_cover), fit.plane_envelope, number(fit.boundary_support), number(fit.eave_support), fit.points));
    }
    let reference = if reference { "External LoD2 building models" } else { "Current pipeline building geometry; no independent height or shape reference" };
    Ok(format!("{{\"reference\":\"{reference}\",\"elevation\":\"{}\",\"limitation\":\"Different acquisition epochs and ground datum sampling; diagnostic plane support, not independent photographic truth\",\"buildings\":[{}]}}", cloud.work_unit, rows.join(",")))
}
