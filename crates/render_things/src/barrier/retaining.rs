//! A retaining wall drawn between the two ground levels it holds apart (LOT173, VEG123): its low
//! face from below the low ground up to the high ground, its back face buried in the high ground,
//! a coping along the top, and end caps; top and bottom follow the ground along the line (the
//! ground with its steps, map::ground). Its colour is its stated material's (the unstated colour
//! when none is stated). A parapet is not invented: a barrier standing on the wall is mapped and
//! drawn on its own.

use super::form::Form;
use super::Def;
use map::ground::Ground;
use map::schema::Barrier;
use render_kit::{Builder, Paint, Pt};

/// draw `br` as a retaining wall when the map states which side its high ground is on; false when
/// it does not (it is then drawn as a free-standing wall)
pub fn draw(b: &mut Builder, br: &Barrier, f: &Form, ground: Option<&Ground>, d: &Def, paint: &Paint) -> bool {
    let (Some(g), Some(side)) = (ground, br.attrs.get("high_side")) else { return false };
    let high_left = side == "left";
    let t = br.thickness.filter(|x| *x > 0.0).unwrap_or(f.slab);
    let [cop_out, cop_h] = f.coping;
    b.stand(Some(0.0));
    let n_runs = br.line.len().saturating_sub(1);
    for (k, s) in br.line.windows(2).enumerate() {
        let Some((u, _)) = render_kit::plane::dir(s[0], s[1]) else { continue };
        // the high side's normal
        let n = if high_left { [-u[1], u[0]] } else { [u[1], -u[0]] };
        let off = |p: Pt, k: f64| [p[0] + n[0] * k, p[1] + n[1] * k];
        let (hi, lo) = (|p: Pt| g.at(off(p, t)), |p: Pt| g.at(off(p, -t)));
        let half = t * 0.5;
        // the faces: low face at -half, back face at +half; corners at each end of the segment
        let top = |p: Pt| hi(p).max(lo(p));
        let bottom = |p: Pt| lo(p).min(hi(p)) - d.footing;
        let (a, e) = (s[0], s[1]);
        let (la, le, ba, be) = (off(a, -half), off(e, -half), off(a, half), off(e, half));
        b.quad([la[0], la[1], bottom(a)], [le[0], le[1], bottom(e)], [le[0], le[1], top(e)], [la[0], la[1], top(a)], paint);
        b.quad([be[0], be[1], bottom(e)], [ba[0], ba[1], bottom(a)], [ba[0], ba[1], top(a)], [be[0], be[1], top(e)], paint);
        // the coping: a slab over the top, overhanging both faces
        let (ca, ce, da, de) = (off(a, -half - cop_out), off(e, -half - cop_out), off(a, half + cop_out), off(e, half + cop_out));
        b.quad([ca[0], ca[1], top(a) + cop_h], [ce[0], ce[1], top(e) + cop_h], [de[0], de[1], top(e) + cop_h], [da[0], da[1], top(a) + cop_h], paint);
        b.quad([ca[0], ca[1], top(a)], [ce[0], ce[1], top(e)], [ce[0], ce[1], top(e) + cop_h], [ca[0], ca[1], top(a) + cop_h], paint);
        b.quad([de[0], de[1], top(e)], [da[0], da[1], top(a)], [da[0], da[1], top(a) + cop_h], [de[0], de[1], top(e) + cop_h], paint);
        // end caps at the line's two ends
        if k == 0 {
            b.quad([ba[0], ba[1], bottom(a)], [la[0], la[1], bottom(a)], [la[0], la[1], top(a)], [ba[0], ba[1], top(a)], paint);
        }
        if k + 1 == n_runs {
            b.quad([le[0], le[1], bottom(e)], [be[0], be[1], bottom(e)], [be[0], be[1], top(e)], [le[0], le[1], top(e)], paint);
        }
    }
    b.stand(None);
    true
}
