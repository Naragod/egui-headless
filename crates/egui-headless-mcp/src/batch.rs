//! A run of steps in one call: each step as the request its tool would send.

use egui_headless::protocol::{self as wire, DEFAULT_MAX_MS, Request};
use schemars::JsonSchema;
use serde::Deserialize;

use crate::args::*;
use crate::schema::check_names;

// One step of ui_batch: a tool name and that tool's arguments, side by side.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct Step {
    /// An act tool, like ui_click; the step's other keys are its arguments.
    pub tool: String,
    #[serde(flatten)]
    pub args: serde_json::Map<String, serde_json::Value>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct BatchArgs {
    #[serde(flatten)]
    pub pick: Pick,
    pub steps: Vec<Step>,
    #[serde(flatten)]
    pub then: Then,
}

/// The batch's requests. Every step but the last reads nothing back; the last reads what the
/// batch asks for, so one call returns one observation. A wait's own reply is the rows it
/// found, which would drop what the steps before it changed, so even a last one reads nothing.
pub fn batch_requests(batch: BatchArgs) -> Result<Vec<Request>, ArgError> {
    if batch.steps.is_empty() {
        return Err(ArgError("steps is empty".into()));
    }
    let last = batch.steps.len() - 1;
    batch
        .steps
        .into_iter()
        .enumerate()
        .map(|(i, step)| {
            let observe = match i == last {
                true => batch.then.observe,
                false => ObserveArg::None,
            };
            step_request(step, observe, batch.then.max_ms)
                .map(|request| quiet(request, i == last))
                .map_err(|ArgError(why)| ArgError(format!("step {}: {why}; no step ran", i + 1)))
        })
        .collect()
}

/// The request with no read of its own, for the acts whose tools take no `observe`.
fn quiet(mut request: Request, last: bool) -> Request {
    match &mut request {
        Request::WaitFor { observe, .. } | Request::WaitGone { observe, .. } => {
            *observe = wire::Observe::None
        }
        Request::Resize { observe, .. } if !last => *observe = wire::Observe::None,
        _ => {}
    }
    request
}

/// The read that shows what a batch's steps changed, as its `observe` asks, when its last
/// step gave none. It waits the default time whatever the batch's own `max_ms`.
pub fn batch_read(batch: &BatchArgs) -> Option<Request> {
    match batch.then.observe {
        ObserveArg::None => None,
        ObserveArg::Diff => Some(Request::Changes {
            max_ms: DEFAULT_MAX_MS,
        }),
        ObserveArg::Scene => Some(Request::Scene {
            format: wire::Format::Rows,
            root: None,
            region: None,
            min_severity: wire::Severity::Note,
            full: false,
            max_ms: DEFAULT_MAX_MS,
        }),
    }
}

pub fn step_request(
    step: Step,
    observe: ObserveArg,
    max_ms: Option<u64>,
) -> Result<Request, ArgError> {
    if let Some(name) = ["app", "observe"]
        .iter()
        .find(|n| step.args.contains_key(**n))
    {
        return Err(ArgError(format!(
            "{name} belongs on the batch, not on a step"
        )));
    }
    match step.tool.as_str() {
        "ui_click" => parse_step::<ClickArgs>(step, observe, max_ms),
        "ui_tap" => parse_step::<TapArgs>(step, observe, max_ms),
        "ui_hold" => parse_step::<HoldArgs>(step, observe, max_ms),
        "ui_swipe" => parse_step::<SwipeArgs>(step, observe, max_ms),
        "ui_pinch" => parse_step::<PinchArgs>(step, observe, max_ms),
        "ui_hover" => parse_step::<HoverArgs>(step, observe, max_ms),
        "ui_type_text" => parse_step::<TypeTextArgs>(step, observe, max_ms),
        "ui_press_key" => parse_step::<PressKeyArgs>(step, observe, max_ms),
        "ui_scroll" => parse_step::<ScrollArgs>(step, observe, max_ms),
        "ui_drag" => parse_step::<DragArgs>(step, observe, max_ms),
        "ui_resize" => parse_step::<ResizeArgs>(step, observe, max_ms),
        "ui_wait_for" => parse_step::<WaitForArgs>(step, observe, max_ms),
        "ui_drop_files" => parse_step::<DropFilesArgs>(step, observe, max_ms),
        "ui_set_clipboard" => parse_step::<SetClipboardArgs>(step, observe, max_ms),
        other => Err(ArgError(format!(
            "{other} cannot be a step; use an act tool like ui_click"
        ))),
    }
}

/// One step as tool `T`, with the batch's observe and its max_ms unless the step names one.
pub fn parse_step<T: ToRequest + serde::de::DeserializeOwned + JsonSchema + 'static>(
    step: Step,
    observe: ObserveArg,
    max_ms: Option<u64>,
) -> Result<Request, ArgError> {
    let schema = rmcp::handler::server::common::schema_for_type::<T>();
    check_names(&step.tool, step.args.keys(), &schema)?;
    let mut args = step.args;
    args.insert("observe".into(), observe_name(observe).into());
    if let Some(ms) = max_ms {
        args.entry("max_ms").or_insert(ms.into());
    }
    parse::<T>(serde_json::Value::Object(args))
}

fn observe_name(observe: ObserveArg) -> &'static str {
    match observe {
        ObserveArg::None => "none",
        ObserveArg::Diff => "diff",
        ObserveArg::Scene => "scene",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use wire::{Modifiers, Observe, Target};

    #[test]
    fn a_batch_runs_every_finger_act() {
        let batch: BatchArgs = serde_json::from_value(json!({"steps": [
            {"tool": "ui_tap", "ref": "w1"},
            {"tool": "ui_hold", "ref": "w1"},
            {"tool": "ui_swipe", "from": "w1", "dy": -9},
            {"tool": "ui_pinch", "ref": "w1", "scale": 2}
        ]}))
        .expect("parse");
        let ops: Vec<String> = batch_requests(batch)
            .expect("map")
            .iter()
            .map(|r| json!(r)["op"].as_str().expect("an op").to_owned())
            .collect();
        assert_eq!(ops, ["tap", "hold", "swipe", "pinch"]);
    }

    #[test]
    fn a_batch_observes_on_its_last_step_alone() {
        let batch: BatchArgs = serde_json::from_value(json!({"steps": [
            {"tool": "ui_type_text", "ref": "w1", "text": "Milk"},
            {"tool": "ui_press_key", "key": "Enter"}
        ], "observe": "scene", "max_ms": 300}))
        .expect("parse");
        let got = batch_requests(batch).expect("map");
        assert_eq!(
            got[0],
            Request::TypeText {
                target: Target::Ref("w1".into()),
                text: "Milk".into(),
                observe: Observe::None,
                max_ms: 300
            }
        );
        assert_eq!(
            got[1],
            Request::PressKey {
                key: "Enter".into(),
                modifiers: Modifiers::default(),
                observe: Observe::Scene,
                max_ms: 300
            }
        );
    }

    fn batch(args: serde_json::Value) -> BatchArgs {
        serde_json::from_value(args).expect("parse")
    }

    #[test]
    fn a_wait_or_resize_inside_a_batch_takes_no_earlier_changes() {
        let wait = json!({"tool": "ui_wait_for", "text": "Saved"});
        let resize = json!({"tool": "ui_resize", "width": 800, "height": 600});
        let observes = |steps: serde_json::Value| -> Vec<Observe> {
            let requests = batch_requests(batch(json!({"steps": steps}))).expect("map");
            let observe = |r: &Request| match r {
                Request::WaitFor { observe, .. } | Request::Resize { observe, .. } => *observe,
                other => panic!("{other:?}"),
            };
            requests.iter().map(observe).collect()
        };
        let (none, diff) = (Observe::None, Observe::Diff);
        assert_eq!(observes(json!([wait, resize, resize])), [none, none, diff]);
        assert_eq!(observes(json!([resize, wait])), [none, none]);
    }

    #[test]
    fn a_batch_read_follows_observe() {
        let read = |observe: &str| {
            batch_read(&batch(
                json!({"steps": [], "observe": observe, "max_ms": 9}),
            ))
        };
        assert_eq!(read("diff"), Some(Request::Changes { max_ms: 1500 }));
        assert!(matches!(
            read("scene"),
            Some(Request::Scene {
                root: None,
                region: None,
                max_ms: 1500,
                ..
            })
        ));
        assert_eq!(read("none"), None);
    }

    #[test]
    fn a_batch_step_refuses_unknown_and_batch_level_names() {
        for (step, want) in [
            (
                json!({"tool": "ui_click", "ref": "w1", "buton": "secondary"}),
                "takes no buton",
            ),
            (
                json!({"tool": "ui_click", "ref": "w1", "observe": "scene"}),
                "observe belongs on the batch",
            ),
            (
                json!({"tool": "ui_click", "ref": "w1", "app": "demo"}),
                "app belongs on the batch",
            ),
        ] {
            let batch: BatchArgs = serde_json::from_value(json!({"steps": [step]})).expect("parse");
            let Err(ArgError(why)) = batch_requests(batch) else {
                panic!("should refuse")
            };
            assert!(why.contains(want), "{why}");
        }
    }

    #[test]
    fn a_batch_names_its_bad_step() {
        let batch: BatchArgs = serde_json::from_value(
            json!({"steps": [{"tool": "ui_click", "ref": "w1"}, {"tool": "app_stop"}]}),
        )
        .expect("parse");
        let Err(ArgError(why)) = batch_requests(batch) else {
            panic!("should fail")
        };
        assert!(why.starts_with("step 2: app_stop"), "{why}");
        assert!(why.ends_with("; no step ran"), "{why}");
    }
}
