//! Turns the engine snapshot into per-slot frame plans: the program output
//! of each canvas (with any transition in flight) and, in Studio mode, the
//! staged scene's preview.

use crate::model::scene::Canvas;
use crate::model::transition::{self, ActiveTransition, FramePlan, TransitionSettings};
use crate::model::{Project, SceneId};

use super::compositor::Slot;

/// `program[i]`: render canvas i's program output; `staged`: the scene to
/// preview in Studio mode (rendered for every canvas in `program_or_preview`).
pub fn build_plans(
    project: &Project,
    tr: Option<&ActiveTransition>,
    now_ms: f64,
    program: [bool; 2],
    staged: Option<SceneId>,
    staged_wanted: [bool; 2],
) -> Vec<(Slot, FramePlan)> {
    let mut plans = Vec::new();
    if let Some(active) = project.active() {
        for c in Canvas::ALL {
            if !program[c.index()] {
                continue;
            }
            let plan = match tr {
                Some(t) if t.to == active.id => {
                    transition::plan(project.scene(t.from), active, c, &t.settings[c.index()], t.progress(c, now_ms))
                }
                _ => transition::plan(None, active, c, &TransitionSettings::default(), 1.0),
            };
            plans.push((Slot::program(c), plan));
        }
    }
    if let Some(scene) = staged.and_then(|id| project.scene(id)) {
        for c in Canvas::ALL {
            if staged_wanted[c.index()] {
                plans.push((Slot::staged(c), FramePlan::Direct(transition::scene_items(scene, c))));
            }
        }
    }
    plans
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::transition::TransitionKind;

    #[test]
    fn plans_program_and_staged() {
        let mut p = Project::default();
        let a = p.scenes[0].id;
        let b = p.add_scene("B");
        let plans = build_plans(&p, None, 0.0, [true, false], Some(b), [true, true]);
        assert_eq!(plans.len(), 3);
        assert_eq!(plans[0].0, Slot::program(Canvas::Landscape));
        assert_eq!(plans[1].0, Slot::staged(Canvas::Landscape));
        assert_eq!(plans[2].0, Slot::staged(Canvas::Portrait));
        // A transition into the active scene uses each canvas' own settings.
        p.active_scene = Some(b);
        let fade = TransitionSettings { kind: TransitionKind::Fade, duration_ms: 1000, ..Default::default() };
        let cut = TransitionSettings { kind: TransitionKind::Cut, ..Default::default() };
        let t = ActiveTransition::new(a, b, 0.0, [fade, cut]);
        let plans = build_plans(&p, Some(&t), 500.0, [true, true], None, [false; 2]);
        assert!(matches!(plans[0].1, FramePlan::Crossfade { .. }));
        assert!(matches!(plans[1].1, FramePlan::Direct(_)));
    }
}
