mod common;

use common::Fixture;
use kwad::detect::{Ctx, Detector, Findings};
use kwad::model::{Action, ActionKind, Proposal};

/// Suggests `suggest` and forbids `forbid` for every file.
struct Fake {
    id: &'static str,
    suggest: Option<Action>,
    forbid: Option<ActionKind>,
}

impl Detector for Fake {
    fn id(&self) -> &'static str {
        self.id
    }
    fn title(&self) -> &'static str {
        self.id
    }
    fn detect(&self, ctx: &Ctx) -> Findings {
        let mut findings = Findings::default();
        for e in &ctx.scan.entries {
            if let Some(action) = &self.suggest {
                let mut p = Proposal::new(e, self.id, format!("reason {}", self.id));
                p.suggested = Some(action.clone());
                findings.proposals.push(p);
            }
            if let Some(kind) = self.forbid {
                findings.forbids.push((e.path.clone(), kind));
            }
        }
        findings
    }
}

fn run(f: &Fixture, fakes: Vec<Fake>) -> Vec<Proposal> {
    let boxed = fakes.into_iter().map(|d| Box::new(d) as Box<dyn Detector>);
    f.detect_at(&f.root(), boxed.collect())
}

#[test]
fn first_suggestion_wins_and_reasons_join() {
    let f = Fixture::new();
    f.file("Downloads/a", "1");
    let to_dir = f.home().join("x");
    let suggest_move = Action::Move { to_dir };
    let first = Fake {
        id: "one",
        suggest: Some(suggest_move.clone()),
        forbid: None,
    };
    let second = Fake {
        id: "two",
        suggest: Some(Action::Trash),
        forbid: None,
    };
    let proposals = run(&f, vec![first, second]);
    assert_eq!(proposals.len(), 1);
    assert_eq!(proposals[0].detector, "one");
    assert_eq!(proposals[0].suggested, Some(suggest_move));
    assert_eq!(proposals[0].reasons, ["reason one", "reason two"]);
}

#[test]
fn forbid_removes_action_from_other_detector() {
    let f = Fixture::new();
    f.file("Downloads/a", "1");
    let first = Fake {
        id: "one",
        suggest: None,
        forbid: Some(ActionKind::Trash),
    };
    let second = Fake {
        id: "two",
        suggest: Some(Action::Trash),
        forbid: None,
    };
    let proposals = run(&f, vec![first, second]);
    assert!(!proposals[0].allowed.contains(&ActionKind::Trash));
    assert_eq!(proposals[0].suggested, None);
}

#[test]
fn items_inside_projects_can_only_be_trashed() {
    let f = Fixture::new();
    f.file("Downloads/p/package.json", "1");
    let suggest = Fake {
        id: "one",
        suggest: Some(Action::Rename {
            new_name: "b".into(),
        }),
        forbid: None,
    };
    let proposals = run(&f, vec![suggest]);
    assert_eq!(proposals[0].allowed, [ActionKind::Trash]);
    assert_eq!(proposals[0].suggested, None);
}
