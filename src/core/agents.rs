//! Native AI coding agent alert tracker and zero-dependency localhost HTTP
//! hook server supporting Antigravity (AGY), Claude Code, Codex, and OpenCode.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const AGENT_HOOK_PORT: u16 = 47832;
const MAX_HTTP_BODY_BYTES: usize = 64 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AgentKind {
    Antigravity,
    Claude,
    Codex,
    OpenCode,
    Custom(String),
}

impl AgentKind {
    pub fn parse(raw: &str) -> Self {
        let s = raw.trim().to_ascii_lowercase();
        match s.as_str() {
            "antigravity" | "agy" | "gemini" => AgentKind::Antigravity,
            "claude" | "claude-code" | "claude_code" => AgentKind::Claude,
            "codex" | "openai" => AgentKind::Codex,
            "opencode" | "open-code" | "open_code" => AgentKind::OpenCode,
            _ => {
                let trimmed = raw.trim();
                if trimmed.is_empty() {
                    AgentKind::Antigravity
                } else {
                    AgentKind::Custom(trimmed.to_string())
                }
            }
        }
    }

    pub fn label(&self) -> &str {
        match self {
            AgentKind::Antigravity => "Antigravity",
            AgentKind::Claude => "Claude",
            AgentKind::Codex => "Codex",
            AgentKind::OpenCode => "OpenCode",
            AgentKind::Custom(name) => name.as_str(),
        }
    }

    pub fn color(&self) -> (f32, f32, f32) {
        match self {
            AgentKind::Antigravity => (0.376, 0.647, 0.980), // #60a5fa
            AgentKind::Claude => (0.880, 0.480, 0.360),      // warm terracotta
            AgentKind::Codex => (0.204, 0.827, 0.600),       // emerald
            AgentKind::OpenCode => (0.655, 0.545, 0.980),    // violet
            AgentKind::Custom(_) => (0.450, 0.720, 0.980),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AgentState {
    Thinking,
    Working,
    Waiting,
    Done,
    Error,
    Idle,
}

impl AgentState {
    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "thinking" | "thought" | "planning" => AgentState::Thinking,
            "working" | "running" | "tool" | "busy" => AgentState::Working,
            "waiting" | "approval" | "permission" | "input" | "needs_input" => AgentState::Waiting,
            "done" | "complete" | "completed" | "finished" | "stop" => AgentState::Done,
            "error" | "failed" | "fail" => AgentState::Error,
            "idle" | "clear" | "dismiss" | "end" => AgentState::Idle,
            _ => AgentState::Thinking,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            AgentState::Thinking => "Thinking",
            AgentState::Working => "Working",
            AgentState::Waiting => "Needs input",
            AgentState::Done => "Done",
            AgentState::Error => "Error",
            AgentState::Idle => "Idle",
        }
    }

    pub fn is_live(self) -> bool {
        matches!(
            self,
            AgentState::Thinking | AgentState::Working | AgentState::Waiting
        )
    }

    pub fn is_toast(self) -> bool {
        matches!(
            self,
            AgentState::Waiting | AgentState::Done | AgentState::Error
        )
    }

    pub fn priority(self) -> u8 {
        match self {
            AgentState::Waiting => 5,
            AgentState::Error => 4,
            AgentState::Working => 3,
            AgentState::Thinking => 2,
            AgentState::Done => 1,
            AgentState::Idle => 0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentAlertEvent {
    pub agent: AgentKind,
    pub state: AgentState,
    pub session_id: String,
    pub title: String,
    pub message: String,
}

#[derive(Clone, Debug)]
pub struct AgentSession {
    pub agent: AgentKind,
    pub state: AgentState,
    pub session_id: String,
    pub title: String,
    pub message: String,
    pub updated_at: Instant,
    pub expires_at: Option<Instant>,
}

#[derive(Default)]
pub struct AgentTracker {
    sessions: Vec<AgentSession>,
}

impl AgentTracker {
    pub fn apply(&mut self, ev: AgentAlertEvent) {
        if ev.state == AgentState::Idle {
            self.sessions
                .retain(|s| !(s.agent == ev.agent && s.session_id == ev.session_id));
            return;
        }
        let now = Instant::now();
        let ttl = match ev.state {
            AgentState::Thinking | AgentState::Working => Duration::from_secs(45),
            AgentState::Waiting => Duration::from_secs(60),
            AgentState::Done => Duration::from_secs(10),
            AgentState::Error => Duration::from_secs(10),
            AgentState::Idle => return,
        };
        if let Some(existing) = self
            .sessions
            .iter_mut()
            .find(|s| s.agent == ev.agent && s.session_id == ev.session_id)
        {
            existing.state = ev.state;
            if !ev.title.is_empty() {
                existing.title = ev.title;
            }
            existing.message = ev.message;
            existing.updated_at = now;
            existing.expires_at = Some(now + ttl);
        } else {
            self.sessions.push(AgentSession {
                agent: ev.agent,
                state: ev.state,
                session_id: ev.session_id,
                title: ev.title,
                message: ev.message,
                updated_at: now,
                expires_at: Some(now + ttl),
            });
        }
    }

    pub fn prune(&mut self) -> bool {
        let now = Instant::now();
        let before = self.sessions.len();
        self.sessions
            .retain(|s| s.expires_at.map(|t| now < t).unwrap_or(true));
        self.sessions.len() != before
    }

    pub fn dismiss_primary(&mut self) -> bool {
        let Some(target_idx) = self.primary_index() else {
            return false;
        };
        self.sessions.remove(target_idx);
        true
    }

    fn primary_index(&self) -> Option<usize> {
        self.sessions
            .iter()
            .enumerate()
            .max_by_key(|(_, s)| (s.state.priority(), s.updated_at))
            .map(|(idx, _)| idx)
    }

    pub fn primary(&self) -> Option<&AgentSession> {
        self.primary_index().map(|i| &self.sessions[i])
    }

    pub fn active_count(&self) -> usize {
        self.sessions.len()
    }

    pub fn next_expiry_ms(&self) -> Option<u32> {
        let now = Instant::now();
        self.sessions
            .iter()
            .filter_map(|s| s.expires_at)
            .map(|t| t.saturating_duration_since(now).as_millis() as u32)
            .min()
            .map(|ms| ms.max(50))
    }
}

fn path_basename(path: &str) -> String {
    path.trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .to_string()
}

fn short_preview(raw: &str, max_chars: usize) -> String {
    let mut out = String::new();
    let mut prev_space = false;
    for ch in raw.chars() {
        let mapped = match ch {
            '\r' | '\n' | '\t' => ' ',
            '`' | '*' => continue,
            c => c,
        };
        if mapped.is_whitespace() {
            if !out.is_empty() && !prev_space {
                out.push(' ');
                prev_space = true;
            }
        } else {
            out.push(mapped);
            prev_space = false;
        }
        if out.chars().count() >= max_chars {
            break;
        }
    }
    let trimmed = out.trim().to_string();
    if raw.chars().count() > max_chars && !trimmed.is_empty() {
        format!("{}…", trimmed.trim_end_matches('…'))
    } else {
        trimmed
    }
}

fn first_preview(
    obj: &serde_json::Map<String, serde_json::Value>,
    keys: &[&str],
    max_chars: usize,
) -> Option<String> {
    for &k in keys {
        if let Some(s) = obj
            .get(k)
            .and_then(|x| x.as_str())
            .filter(|s| !s.trim().is_empty())
        {
            let p = short_preview(s, max_chars);
            if !p.is_empty() {
                return Some(p);
            }
        }
    }
    None
}

fn friendly_tool_label(name: &str) -> String {
    let lower = name.trim().to_ascii_lowercase();
    match lower.as_str() {
        "run_command" | "bash" | "shell" | "powershell" => "Running command…".to_string(),
        "read_file" | "view_file" | "read" => "Reading files…".to_string(),
        "edit_file" | "write_file" | "edit" | "write" | "multiedit" => "Editing files…".to_string(),
        "search_web" | "web_search" | "webfetch" => "Searching web…".to_string(),
        "grep" | "glob" | "search" => "Searching code…".to_string(),
        _ if lower.is_empty() => "Working…".to_string(),
        _ => format!("Using {}…", name.trim()),
    }
}

pub fn parse_incoming_json(body: &str) -> Option<AgentAlertEvent> {
    let v: serde_json::Value = serde_json::from_str(body.trim()).ok()?;
    let obj = v.as_object()?;

    // 1. Antigravity (AGY) raw lifecycle hook format (`hookEventName` camelCase)
    if let Some(ev_name) = obj.get("hookEventName").and_then(|x| x.as_str()) {
        let session_id = obj
            .get("conversationId")
            .and_then(|x| x.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("agy-default")
            .to_string();
        let title = obj
            .get("cwd")
            .and_then(|x| x.as_str())
            .filter(|s| !s.is_empty())
            .or_else(|| {
                obj.get("workspacePaths")
                    .and_then(|a| a.as_array())
                    .and_then(|a| a.first())
                    .and_then(|x| x.as_str())
            })
            .map(path_basename)
            .unwrap_or_default();

        let (state, message) = match ev_name {
            "PreInvocation" => {
                let msg = first_preview(obj, &["lastUserInput"], 52)
                    .unwrap_or_else(|| "Thinking…".to_string());
                (AgentState::Thinking, msg)
            }
            "PreToolUse" => {
                let tool_name = obj
                    .get("toolCall")
                    .and_then(|tc| tc.get("name"))
                    .and_then(|x| x.as_str())
                    .unwrap_or("");
                (AgentState::Working, friendly_tool_label(tool_name))
            }
            "PostToolUse" => {
                if let Some(err) = first_preview(obj, &["error"], 72) {
                    (AgentState::Error, err)
                } else {
                    (AgentState::Thinking, "Thinking…".to_string())
                }
            }
            "Stop" => {
                let msg = first_preview(
                    obj,
                    &["response", "lastAssistantMessage", "message", "summary"],
                    140,
                )
                .unwrap_or_else(|| "Finished turn".to_string());
                (AgentState::Done, msg)
            }
            "SessionStart" => (AgentState::Idle, String::new()),
            _ => return None,
        };
        return Some(AgentAlertEvent {
            agent: AgentKind::Antigravity,
            state,
            session_id,
            title,
            message,
        });
    }

    // 2. Claude Code raw hook format (`hook_event_name` snake_case)
    if let Some(ev_name) = obj.get("hook_event_name").and_then(|x| x.as_str()) {
        let session_id = obj
            .get("session_id")
            .and_then(|x| x.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("claude-default")
            .to_string();
        let title = obj
            .get("cwd")
            .and_then(|x| x.as_str())
            .map(path_basename)
            .unwrap_or_default();

        let (state, message) = match ev_name {
            "UserPromptSubmit" => {
                let msg =
                    first_preview(obj, &["prompt"], 52).unwrap_or_else(|| "Thinking…".to_string());
                (AgentState::Thinking, msg)
            }
            "PreToolUse" => {
                let tool_name = obj.get("tool_name").and_then(|x| x.as_str()).unwrap_or("");
                (AgentState::Working, friendly_tool_label(tool_name))
            }
            "PostToolUse" => (AgentState::Thinking, "Thinking…".to_string()),
            "Notification" | "PermissionRequest" => {
                let msg = first_preview(obj, &["message"], 72)
                    .unwrap_or_else(|| "Needs approval".to_string());
                (AgentState::Waiting, msg)
            }
            "Stop" | "SubagentStop" => {
                let msg = first_preview(obj, &["last_assistant_message", "message", "summary"], 72)
                    .unwrap_or_else(|| "Finished turn".to_string());
                (AgentState::Done, msg)
            }
            "SessionEnd" => (AgentState::Idle, String::new()),
            _ => return None,
        };
        return Some(AgentAlertEvent {
            agent: AgentKind::Claude,
            state,
            session_id,
            title,
            message,
        });
    }

    // 3. Native Bloom JSON format (`{ agent, state, session_id?, title?, message? }`)
    if obj.contains_key("agent") || obj.contains_key("state") {
        let agent = obj
            .get("agent")
            .and_then(|x| x.as_str())
            .map(AgentKind::parse)
            .unwrap_or(AgentKind::Antigravity);
        let state = obj
            .get("state")
            .and_then(|x| x.as_str())
            .map(AgentState::parse)
            .unwrap_or(AgentState::Thinking);
        let session_id = obj
            .get("session_id")
            .and_then(|x| x.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| agent.label())
            .to_string();
        let title = obj
            .get("title")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let message = obj
            .get("message")
            .and_then(|x| x.as_str())
            .unwrap_or(match state {
                AgentState::Thinking => "Thinking…",
                AgentState::Working => "Working…",
                AgentState::Waiting => "Needs input",
                AgentState::Done => "Finished turn",
                AgentState::Error => "Encountered an error",
                AgentState::Idle => "",
            })
            .trim()
            .to_string();
        return Some(AgentAlertEvent {
            agent,
            state,
            session_id,
            title,
            message,
        });
    }

    None
}

pub fn run_agent_http_server(
    port: u16,
    emit: impl Fn(AgentAlertEvent) + Send + 'static,
    shutdown: Arc<AtomicBool>,
) {
    let Ok(listener) = TcpListener::bind(("127.0.0.1", port)) else {
        return;
    };

    for stream in listener.incoming() {
        if shutdown.load(Ordering::Relaxed) {
            break;
        }
        let Ok(mut stream) = stream else {
            continue;
        };
        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
        handle_connection(&mut stream, &emit);
    }
}

pub fn wake_agent_http_server(port: u16) {
    let addr: SocketAddr = ([127, 0, 0, 1], port).into();
    let _ = TcpStream::connect_timeout(&addr, Duration::from_millis(120));
}

fn handle_connection(stream: &mut TcpStream, emit: &impl Fn(AgentAlertEvent)) {
    let mut buf = Vec::with_capacity(2048);
    let mut chunk = [0u8; 2048];
    let mut header_end = None;
    let mut content_len = 0usize;

    while let Ok(n) = stream.read(&mut chunk) {
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
        if header_end.is_none() {
            if let Some(pos) = find_header_end(&buf) {
                header_end = Some(pos);
                let headers = String::from_utf8_lossy(&buf[..pos]);
                content_len = parse_content_length(&headers).min(MAX_HTTP_BODY_BYTES);
            }
        }
        if let Some(pos) = header_end {
            let body_start = pos + 4;
            if buf.len() >= body_start + content_len {
                break;
            }
        }
        if buf.len() >= MAX_HTTP_BODY_BYTES + 8192 {
            break;
        }
    }

    let Some(pos) = header_end else {
        return;
    };
    let head = String::from_utf8_lossy(&buf[..pos]);
    let first_line = head.lines().next().unwrap_or("");
    let mut parts = first_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let path = parts.next().unwrap_or("/");

    if method.eq_ignore_ascii_case("GET") && path.starts_with("/health") {
        let _ = stream.write_all(
            b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 11\r\nConnection: close\r\n\r\n{\"ok\":true}",
        );
        return;
    }

    if method.eq_ignore_ascii_case("POST") {
        let body_start = pos + 4;
        let body_end = (body_start + content_len).min(buf.len());
        let body = String::from_utf8_lossy(&buf[body_start..body_end]);
        if let Some(ev) = parse_incoming_json(&body) {
            emit(ev);
        }
    }

    // Always return valid empty JSON object `{}` so strict protojson hooks (AGY) pass cleanly.
    let _ = stream.write_all(
        b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}",
    );
}

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n")
}

fn parse_content_length(headers: &str) -> usize {
    for line in headers.lines().skip(1) {
        if let Some((k, v)) = line.split_once(':') {
            if k.trim().eq_ignore_ascii_case("content-length") {
                return v.trim().parse::<usize>().unwrap_or(0);
            }
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_antigravity_hook_payloads() {
        let raw_invoke =
            r#"{"hookEventName":"PreInvocation","conversationId":"abc","cwd":"C:\\dev\\bloom"}"#;
        let ev = parse_incoming_json(raw_invoke).unwrap();
        assert_eq!(ev.agent, AgentKind::Antigravity);
        assert_eq!(ev.state, AgentState::Thinking);
        assert_eq!(ev.session_id, "abc");
        assert_eq!(ev.title, "bloom");

        let raw_tool = r#"{"hookEventName":"PreToolUse","conversationId":"abc","toolCall":{"name":"run_command"}}"#;
        let ev = parse_incoming_json(raw_tool).unwrap();
        assert_eq!(ev.state, AgentState::Working);
        assert_eq!(ev.message, "Running command…");

        let raw_stop = r#"{"hookEventName":"Stop","conversationId":"abc"}"#;
        let ev = parse_incoming_json(raw_stop).unwrap();
        assert_eq!(ev.state, AgentState::Done);

        let raw_err =
            r#"{"hookEventName":"PostToolUse","conversationId":"abc","error":"exit status 1"}"#;
        let ev = parse_incoming_json(raw_err).unwrap();
        assert_eq!(ev.state, AgentState::Error);
        assert_eq!(ev.message, "exit status 1");
    }

    #[test]
    fn parses_claude_code_hook_payloads() {
        let raw = r#"{"hook_event_name":"PreToolUse","session_id":"s1","cwd":"/home/u/app","tool_name":"Edit"}"#;
        let ev = parse_incoming_json(raw).unwrap();
        assert_eq!(ev.agent, AgentKind::Claude);
        assert_eq!(ev.state, AgentState::Working);
        assert_eq!(ev.title, "app");
        assert_eq!(ev.message, "Editing files…");

        let wait =
            r#"{"hook_event_name":"PermissionRequest","session_id":"s1","message":"Allow bash?"}"#;
        let ev = parse_incoming_json(wait).unwrap();
        assert_eq!(ev.state, AgentState::Waiting);
        assert_eq!(ev.message, "Allow bash?");
    }

    #[test]
    fn parses_native_bloom_json_and_tracks_priority() {
        let ev_think =
            parse_incoming_json(r#"{"agent":"codex","state":"thinking","message":"Planning"}"#)
                .unwrap();
        assert_eq!(ev_think.agent, AgentKind::Codex);
        assert_eq!(ev_think.state, AgentState::Thinking);

        let ev_wait =
            parse_incoming_json(r#"{"agent":"opencode","state":"waiting","message":"Approve"}"#)
                .unwrap();

        let mut tracker = AgentTracker::default();
        tracker.apply(ev_think);
        assert_eq!(tracker.active_count(), 1);
        assert_eq!(tracker.primary().unwrap().agent, AgentKind::Codex);

        tracker.apply(ev_wait);
        assert_eq!(tracker.active_count(), 2);
        assert_eq!(tracker.primary().unwrap().agent, AgentKind::OpenCode);

        assert!(tracker.dismiss_primary());
        assert_eq!(tracker.active_count(), 1);
        assert_eq!(tracker.primary().unwrap().agent, AgentKind::Codex);

        tracker.apply(AgentAlertEvent {
            agent: AgentKind::Codex,
            state: AgentState::Idle,
            session_id: "Codex".to_string(),
            title: String::new(),
            message: String::new(),
        });
        assert_eq!(tracker.active_count(), 0);
        assert!(tracker.primary().is_none());
    }
}
