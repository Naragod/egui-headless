//! The MCP tools. Each app tool manages processes; each ui tool sends one wire request.

use std::path::PathBuf;
use std::sync::Arc;

use egui_headless::protocol::{ErrorKind, Reply, Request};
use rmcp::handler::server::tool::ToolCallContext;
use rmcp::handler::server::{router::tool::ToolRouter, wrapper::Parameters};
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, Implementation, ServerCapabilities,
    ServerConfig,
};
use rmcp::service::RequestContext;
use rmcp::{ErrorData, RoleServer, ServerHandler, tool, tool_handler, tool_router};

use crate::apps::{App, Apps};
use crate::args::*;
use crate::batch::{BatchArgs, batch_read, batch_requests};
use crate::outcome::{
    After, Fail, act_lines, fail_result, key_stop, reply_fail, reply_result, scroll_line,
    step_fail, text_result, wait_line, with_lines_ahead,
};
use crate::schema::{check_names, slim_schema};

const INSTRUCTIONS: &str = "Test an egui app with no window; the screen reads as text. app_start, then ui_scene \
once, then act by name, like \"Save\", or by ref, like w3f9ak2. For a phone or tablet give app_start its surface, then \
ui_tap, not ui_click. Each act returns a diff since your last read: + new, - gone, \
~ changed, ! new flag. Put a run of steps in one ui_batch (fill, submit, check) for one diff.
Shared arguments: app (default the last started); name, as a row quotes it, plus role if two share it; ref from a read, or x and y in points; region: [x, y, \
width, height] in points; root: a ref, read it and what it holds; observe: diff (default), none, or scene; max_ms, the wait (default 1500, at most 60000).
A diff longer than the scene comes back as a summary. Read with ui_find, or ui_scene with root or region, before a whole ui_scene. A ui_screenshot costs about 1,300 \
tokens at 1280x780: take one for color, icons, or chart shapes, never for words. \
app_stop when done.";

#[derive(Clone)]
pub struct Server {
    apps: Arc<Apps>,
    tool_router: ToolRouter<Self>,
}

fn text_or_fail(result: Result<String, Fail>) -> CallToolResult {
    result.map(text_result).unwrap_or_else(fail_result)
}

/// What a step before a batch's last adds to the reply: where a key moved focus, what a
/// finger or a drag showed on its way, and any note.
fn step_said(index: usize, request: &Request, reply: &str) -> Option<String> {
    match request {
        Request::PressKey { .. } => Some(key_stop(index, reply)),
        Request::WaitFor { text, .. } | Request::WaitGone { text, .. } => {
            wait_line(index, text, reply)
        }
        Request::Scroll { .. } | Request::Swipe { .. } => scroll_line(index, reply),
        _ => act_lines(index, reply),
    }
}

/// The reply to a batch's own read; `None` when it asked for none, or the app gave none, as one
/// on an older crate.
async fn read_after(app: &App, read: Option<&Request>) -> Option<Reply> {
    let reply = app.send(read?).await.ok()?;
    reply.ok.then_some(reply)
}

impl Server {
    pub fn new(apps: Arc<Apps>) -> Self {
        let mut tool_router = Self::tool_router();
        for route in tool_router.map.values_mut() {
            let mut schema = serde_json::Value::Object((*route.attr.input_schema).clone());
            slim_schema(&mut schema);
            if let serde_json::Value::Object(slim) = schema {
                route.attr.input_schema = Arc::new(slim);
            }
        }
        Self { apps, tool_router }
    }

    /// Sends one request and renders the reply; arguments that did not map fail before any I/O.
    async fn send(
        &self,
        app: Option<String>,
        request: Result<Request, ArgError>,
    ) -> CallToolResult {
        let request = match request {
            Ok(request) => request,
            Err(e) => return fail_result(e.into()),
        };
        match self.apps.call(app.as_deref(), &request).await {
            Ok(reply) => reply_result(reply),
            Err(fail) => fail_result(fail),
        }
    }

    /// Sends requests in order and stops at the first failure, naming its step. What the steps
    /// before it said goes ahead of the last step's reply, or after a failure's words. `read`
    /// shows what the steps changed when the last one that ran did not. No step goes out once
    /// the client has cancelled the call.
    async fn send_batch(
        &self,
        app: Option<String>,
        requests: Vec<Request>,
        read: Option<Request>,
        cancelled: impl Fn() -> bool,
    ) -> CallToolResult {
        // The default app can change on the way, and every step goes to the same one.
        let app = match self.apps.pick(app.as_deref()) {
            Ok(app) => app,
            Err(fail) => return fail_result(fail),
        };
        let total = requests.len();
        let mut last = None;
        let mut said = Vec::new();
        for (i, request) in requests.iter().enumerate() {
            if cancelled() {
                return text_result("cancelled");
            }
            let sent = app.send(request).await;
            let reply = match sent {
                Ok(reply) if reply.ok => reply,
                Ok(reply) => {
                    let after = match i > 0 && reply.error != Some(ErrorKind::UiBlocked) {
                        true => read_after(&app, read.as_ref()).await,
                        false => None,
                    };
                    let after = after.map_or(After::Unread, |read| After::Read(read.text));
                    return fail_result(step_fail(i, total, &reply_fail(&reply), &said, &after));
                }
                Err(fail) => {
                    return fail_result(step_fail(i, total, &fail, &said, &After::Gone));
                }
            };
            if i + 1 < total {
                said.extend(step_said(i, request, &reply.text));
            }
            last = Some(reply);
        }
        if let Some(Request::WaitFor { text, .. } | Request::WaitGone { text, .. }) =
            requests.last()
            && let Some(changes) = read_after(&app, read.as_ref()).await
        {
            let proof = last.and_then(|reply| wait_line(total - 1, text, &reply.text));
            said.push(proof.unwrap_or_else(|| format!("step {total} found \"{text}\"")));
            last = Some(changes);
        }
        last.map(|reply| reply_result(with_lines_ahead(reply, &said)))
            .unwrap_or_else(|| text_result("no steps"))
    }
}

#[tool_router]
impl Server {
    #[tool(
        description = "Start an app off screen. On building, call again with the same arguments; a running app's name restarts it. Example: {\"command\": \"cargo\", \"args\": [\"run\", \"--example\", \"demo\"], \"size\": [640, 480]}"
    )]
    async fn app_start(&self, Parameters(a): Parameters<StartArgs>) -> CallToolResult {
        let (name, spec, wait) = a.into_launch();
        text_or_fail(self.apps.start(name, spec, wait).await)
    }

    #[tool(
        description = "Connect to an app started another way, by its ready file. Example: {\"ready_file\": \"/tmp/todo-ready.json\"}"
    )]
    async fn app_attach(&self, Parameters(a): Parameters<AttachArgs>) -> CallToolResult {
        text_or_fail(self.apps.attach(a.app, PathBuf::from(a.ready_file)).await)
    }

    #[tool(description = "Stop an app and its processes; an attached app is let go. Example: {}")]
    async fn app_stop(&self, Parameters(a): Parameters<Pick>) -> CallToolResult {
        text_or_fail(self.apps.stop(a.app.as_deref()).await)
    }

    #[tool(description = "List apps and their state; * marks the default. Example: {}")]
    async fn app_list(&self) -> CallToolResult {
        text_result(self.apps.list())
    }

    #[tool(
        description = "Read stdout, stderr, and app records (panics, links, copies). Example: {\"stream\": \"stderr\"}"
    )]
    async fn app_log(&self, Parameters(a): Parameters<LogArgs>) -> CallToolResult {
        let since = match a.since() {
            Ok(since) => since,
            Err(e) => return fail_result(e.into()),
        };
        text_or_fail(self.apps.log(a.pick.app.as_deref(), a.stream, since).await)
    }

    #[tool(description = "List the app's commands, like loading sample data. Example: {}")]
    async fn app_commands(&self, Parameters(a): Parameters<Pick>) -> CallToolResult {
        self.send(a.app, Ok(Request::Info)).await
    }

    #[tool(
        description = "Run an app command; returns its result and a diff. Example: {\"name\": \"seed\", \"args\": {\"n\": 20}}"
    )]
    async fn app_command(&self, Parameters(a): Parameters<CommandArgs>) -> CallToolResult {
        self.send(a.pick.app.clone(), a.request()).await
    }

    #[tool(
        description = "The whole screen as text rows with refs, states, and flags. Example: {} or {\"root\": \"w3f9ak2\"}"
    )]
    async fn ui_scene(&self, Parameters(a): Parameters<SceneArgs>) -> CallToolResult {
        self.send(a.pick.app.clone(), a.request()).await
    }

    #[tool(
        description = "Rows holding some words, scrolled out ones too; the cheapest read. Example: {\"text\": \"Save\"}"
    )]
    async fn ui_find(&self, Parameters(a): Parameters<FindArgs>) -> CallToolResult {
        self.send(a.pick.app.clone(), a.request()).await
    }

    #[tool(
        description = "Side edges boxes share, and edges a few points off one. Example: {} or {\"region\": [0, 0, 640, 200]}"
    )]
    async fn ui_edges(&self, Parameters(a): Parameters<EdgesArgs>) -> CallToolResult {
        self.send(a.pick.app.clone(), a.request()).await
    }

    #[tool(
        description = "A picture; a region costs less. For color, icons, chart shapes, or a final proof. Example: {\"region\": [0, 0, 300, 200]}"
    )]
    async fn ui_screenshot(&self, Parameters(a): Parameters<ScreenshotArgs>) -> CallToolResult {
        self.send(a.pick.app.clone(), a.request()).await
    }

    #[tool(
        description = "Click a name, ref, or point; refused when disabled, out of view, or covered. Example: {\"name\": \"Save\", \"role\": \"button\"}"
    )]
    async fn ui_click(&self, Parameters(a): Parameters<ClickArgs>) -> CallToolResult {
        self.send(a.pick.app.clone(), a.request()).await
    }

    #[tool(description = "Tap with a finger. Example: {\"name\": \"Save\"}")]
    async fn ui_tap(&self, Parameters(a): Parameters<TapArgs>) -> CallToolResult {
        self.send(a.pick.app.clone(), a.request()).await
    }

    #[tool(
        description = "Hold a finger still: a long press, a tooltip, a pressed color. Example: {\"ref\": \"w3f9ak2\", \"ms\": 300, \"path\": \"/tmp/held.png\"}"
    )]
    async fn ui_hold(&self, Parameters(a): Parameters<HoldArgs>) -> CallToolResult {
        self.send(a.pick.app.clone(), a.request()).await
    }

    #[tool(
        description = "Swipe a finger; negative dy goes down a list. Example: {\"from\": \"w3f9ak2\", \"dy\": -300}"
    )]
    async fn ui_swipe(&self, Parameters(a): Parameters<SwipeArgs>) -> CallToolResult {
        self.send(a.pick.app.clone(), a.request()).await
    }

    #[tool(description = "Pinch; above 1 spreads. Example: {\"ref\": \"w3f9ak2\", \"scale\": 2}")]
    async fn ui_pinch(&self, Parameters(a): Parameters<PinchArgs>) -> CallToolResult {
        self.send(a.pick.app.clone(), a.request()).await
    }

    #[tool(
        description = "Hover a name, ref, or point; ends with the tooltip, or tooltip: none. Example: {\"ref\": \"w3f9ak2\"}"
    )]
    async fn ui_hover(&self, Parameters(a): Parameters<HoverArgs>) -> CallToolResult {
        self.send(a.pick.app.clone(), a.request()).await
    }

    #[tool(
        description = "Hover each ref or point; a line each: tooltip, new flags. Example: {\"targets\": [\"w3f9ak2\", [330, 320]]}"
    )]
    async fn ui_hover_many(&self, Parameters(a): Parameters<HoverManyArgs>) -> CallToolResult {
        self.send(a.pick.app.clone(), a.request()).await
    }

    #[tool(
        description = "Focus a field, then type after its words. Example: {\"name\": \"New task\", \"text\": \"Buy milk\"}"
    )]
    async fn ui_type_text(&self, Parameters(a): Parameters<TypeTextArgs>) -> CallToolResult {
        self.send(a.pick.app.clone(), a.request()).await
    }

    #[tool(
        description = "Press a key; the reply names the focus. Example: {\"key\": \"Tab\"} or {\"key\": \"A\", \"modifiers\": [\"command\"]}"
    )]
    async fn ui_press_key(&self, Parameters(a): Parameters<PressKeyArgs>) -> CallToolResult {
        self.send(a.pick.app.clone(), a.request()).await
    }

    #[tool(
        description = "Scroll at a ref or a point; negative dy goes down. Example: {\"ref\": \"w3f9ak2\", \"dy\": -300}"
    )]
    async fn ui_scroll(&self, Parameters(a): Parameters<ScrollArgs>) -> CallToolResult {
        self.send(a.pick.app.clone(), a.request()).await
    }

    #[tool(
        description = "Drag from a ref or point to another. Example: {\"from\": \"w3f9ak2\", \"to\": [400, 120]}"
    )]
    async fn ui_drag(&self, Parameters(a): Parameters<DragArgs>) -> CallToolResult {
        self.send(a.pick.app.clone(), a.request()).await
    }

    #[tool(description = "Resize the window. Example: {\"width\": 800, \"height\": 600}")]
    async fn ui_resize(&self, Parameters(a): Parameters<ResizeArgs>) -> CallToolResult {
        self.send(a.pick.app.clone(), a.request()).await
    }

    #[tool(
        description = "Wait until words show, or with gone until none are left. Example: {\"text\": \"Saved\", \"max_ms\": 5000}"
    )]
    async fn ui_wait_for(&self, Parameters(a): Parameters<WaitForArgs>) -> CallToolResult {
        self.send(a.pick.app.clone(), a.request()).await
    }

    #[tool(description = "Drop files on the window. Example: {\"paths\": [\"/tmp/data.csv\"]}")]
    async fn ui_drop_files(&self, Parameters(a): Parameters<DropFilesArgs>) -> CallToolResult {
        self.send(a.pick.app.clone(), a.request()).await
    }

    #[tool(description = "Set what the app's next paste reads. Example: {\"text\": \"hi\"}")]
    async fn ui_set_clipboard(
        &self,
        Parameters(a): Parameters<SetClipboardArgs>,
    ) -> CallToolResult {
        self.send(a.pick.app.clone(), a.request()).await
    }

    #[tool(
        description = "Run act steps in one call for one diff at the end; stops at the first error. app and observe go on the batch. Example: {\"steps\": [{\"tool\": \"ui_type_text\", \"ref\": \"w3f9ak2\", \"text\": \"Milk\"}, {\"tool\": \"ui_press_key\", \"key\": \"Enter\"}]}"
    )]
    async fn ui_batch(
        &self,
        Parameters(a): Parameters<BatchArgs>,
        context: RequestContext<RoleServer>,
    ) -> CallToolResult {
        let app = a.pick.app.clone();
        let read = batch_read(&a);
        match batch_requests(a) {
            Ok(requests) => {
                let cancelled = || context.ct.is_cancelled();
                self.send_batch(app, requests, read, cancelled).await
            }
            Err(e) => fail_result(e.into()),
        }
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for Server {
    /// Refuses argument names a tool does not take before the call runs.
    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let tool = self.tool_router.get(&request.name);
        let given = request.arguments.iter().flat_map(|args| args.keys());
        if let Some(Err(e)) = tool.map(|t| check_names(&t.name, given, &t.input_schema)) {
            return Ok(fail_result(e.into()).into());
        }
        let call = ToolCallContext::new(self, request, context);
        self.tool_router.call(call).await
    }

    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new(
                env!("CARGO_PKG_NAME"),
                env!("CARGO_PKG_VERSION"),
            ))
            .with_instructions(INSTRUCTIONS)
    }
}
