use crate::{
    config::AppConfig,
    memory::{MemoryEntry, MemoryStore, SqliteMemoryStore},
};
use anyhow::Result;
use crossterm::{
    event::{self, Event, KeyCode, KeyEvent, KeyModifiers},
    execute,
    terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
};
use ratatui::{
    backend::CrosstermBackend,
    layout::{Alignment, Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, List, ListItem, Paragraph, Wrap},
    Frame, Terminal,
};
use std::{io, time::Duration};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum View {
    Runs,
    Memory,
    Files,
    Workspaces,
    Guardrails,
    Config,
    Logs,
}

impl View {
    fn all() -> [View; 7] {
        [
            View::Runs,
            View::Memory,
            View::Files,
            View::Workspaces,
            View::Guardrails,
            View::Config,
            View::Logs,
        ]
    }

    fn label(self) -> &'static str {
        match self {
            View::Runs => "Runs",
            View::Memory => "Memory",
            View::Files => "Files",
            View::Workspaces => "Workspaces",
            View::Guardrails => "Guardrails",
            View::Config => "Config",
            View::Logs => "Logs",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InputMode {
    Navigate,
    NewRun,
    Search,
}

struct TuiApp {
    config: AppConfig,
    memories: Vec<MemoryEntry>,
    workspaces: Vec<String>,
    selected_view: View,
    selected_nav: usize,
    selected_item: usize,
    input_mode: InputMode,
    input: String,
    status: String,
    show_help: bool,
    daemon_health: String,
}

impl TuiApp {
    fn new(config: AppConfig, memory: &SqliteMemoryStore) -> Result<Self> {
        let memories = memory.list_memories(50)?;
        let workspaces = memory
            .list_workspaces()?
            .into_iter()
            .map(|root| root.display().to_string())
            .collect::<Vec<_>>();
        Ok(Self {
            config,
            memories,
            workspaces,
            selected_view: View::Runs,
            selected_nav: 0,
            selected_item: 0,
            input_mode: InputMode::Navigate,
            input: String::new(),
            status: "Radix command center ready".to_string(),
            show_help: false,
            daemon_health: "not checked".to_string(),
        })
    }

    fn set_view(&mut self, view: View) {
        self.selected_view = view;
        self.selected_nav = View::all()
            .iter()
            .position(|candidate| *candidate == view)
            .unwrap_or(0);
        self.selected_item = 0;
    }

    fn handle_key(&mut self, key: KeyEvent, memory: &SqliteMemoryStore) -> Result<bool> {
        if self.show_help {
            self.show_help = false;
            return Ok(false);
        }

        match self.input_mode {
            InputMode::NewRun | InputMode::Search => return self.handle_input_key(key, memory),
            InputMode::Navigate => {}
        }

        match key.code {
            KeyCode::Char('q') => return Ok(true),
            KeyCode::Char('?') => self.show_help = true,
            KeyCode::Tab => {
                self.selected_nav = (self.selected_nav + 1) % View::all().len();
                self.selected_view = View::all()[self.selected_nav];
            }
            KeyCode::BackTab => {
                self.selected_nav = self
                    .selected_nav
                    .checked_sub(1)
                    .unwrap_or(View::all().len() - 1);
                self.selected_view = View::all()[self.selected_nav];
            }
            KeyCode::Down | KeyCode::Char('j') => {
                self.selected_item = self.selected_item.saturating_add(1)
            }
            KeyCode::Up | KeyCode::Char('k') => {
                self.selected_item = self.selected_item.saturating_sub(1)
            }
            KeyCode::Char('/') => {
                self.input_mode = InputMode::Search;
                self.input.clear();
                self.status = "Search memory".to_string();
            }
            KeyCode::Char('n') => {
                self.input_mode = InputMode::NewRun;
                self.input.clear();
                self.status = "Draft a new Radix goal".to_string();
            }
            KeyCode::Char('m') => self.set_view(View::Memory),
            KeyCode::Char('f') => self.set_view(View::Files),
            _ => {}
        }
        Ok(false)
    }

    fn handle_input_key(&mut self, key: KeyEvent, memory: &SqliteMemoryStore) -> Result<bool> {
        match key.code {
            KeyCode::Esc => {
                self.input_mode = InputMode::Navigate;
                self.input.clear();
                self.status = "Cancelled input".to_string();
            }
            KeyCode::Enter => {
                match self.input_mode {
                    InputMode::Search => {
                        self.memories = memory.search_memories(&self.input, 50)?;
                        self.selected_item = 0;
                        self.set_view(View::Memory);
                        self.status = format!("Memory search: {}", self.input);
                    }
                    InputMode::NewRun => {
                        self.set_view(View::Runs);
                        self.status = format!("Run queued locally: {}", self.input);
                    }
                    InputMode::Navigate => {}
                }
                self.input_mode = InputMode::Navigate;
                self.input.clear();
            }
            KeyCode::Backspace => {
                self.input.pop();
            }
            KeyCode::Char(char) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.input.push(char);
            }
            _ => {}
        }
        Ok(false)
    }
}

pub async fn run(config: AppConfig, memory: SqliteMemoryStore) -> Result<()> {
    let mut app = TuiApp::new(config, &memory)?;
    app.daemon_health = check_daemon_health(&app.config).await;

    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;

    let result = run_loop(&mut terminal, &mut app, &memory);

    disable_raw_mode()?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen)?;
    terminal.show_cursor()?;
    result
}

async fn check_daemon_health(config: &AppConfig) -> String {
    let url = format!("http://{}/health", config.daemon.bind);
    match reqwest::get(url).await {
        Ok(response) if response.status().is_success() => "connected".to_string(),
        Ok(response) => format!("unhealthy ({})", response.status()),
        Err(_) => "offline; direct local mode".to_string(),
    }
}

fn run_loop(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    app: &mut TuiApp,
    memory: &SqliteMemoryStore,
) -> Result<()> {
    loop {
        terminal.draw(|frame| draw(frame, app))?;
        if event::poll(Duration::from_millis(200))? {
            if let Event::Key(key) = event::read()? {
                if app.handle_key(key, memory)? {
                    break;
                }
            }
        }
    }
    Ok(())
}

fn draw(frame: &mut Frame<'_>, app: &TuiApp) {
    let outer = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(5), Constraint::Length(3)])
        .split(frame.area());
    let body = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Length(22),
            Constraint::Percentage(55),
            Constraint::Percentage(45),
        ])
        .split(outer[0]);

    draw_nav(frame, app, body[0]);
    draw_center(frame, app, body[1]);
    draw_context(frame, app, body[2]);
    draw_command_bar(frame, app, outer[1]);

    if app.show_help {
        draw_help(frame, centered_rect(62, 42, frame.area()));
    }
}

fn draw_nav(frame: &mut Frame<'_>, app: &TuiApp, area: Rect) {
    let items = View::all()
        .iter()
        .enumerate()
        .map(|(index, view)| {
            let style = if index == app.selected_nav {
                Style::default()
                    .fg(Color::Black)
                    .bg(Color::Cyan)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(Color::Gray)
            };
            ListItem::new(Line::from(Span::styled(view.label(), style)))
        })
        .collect::<Vec<_>>();
    let list = List::new(items).block(
        Block::default()
            .title(" Radix ")
            .borders(Borders::ALL)
            .border_style(Style::default().fg(Color::DarkGray)),
    );
    frame.render_widget(list, area);
}

fn draw_center(frame: &mut Frame<'_>, app: &TuiApp, area: Rect) {
    let title = format!(" {} ", app.selected_view.label());
    let lines = match app.selected_view {
        View::Runs => vec![
            Line::from("Plan-act-reflect engine"),
            Line::from(""),
            Line::from("n: start a new local goal"),
            Line::from(
                "The first implementation records plans, reflections, memory, and event logs.",
            ),
            Line::from("Use `radix run \"goal\"` for immediate execution."),
        ],
        View::Memory => app
            .memories
            .iter()
            .map(|memory| Line::from(format!("[{}] {}", memory.kind, memory.content)))
            .collect(),
        View::Files => app
            .config
            .workspaces
            .iter()
            .map(|root| Line::from(format!("Workspace root: {}", root.display())))
            .collect(),
        View::Workspaces => app
            .workspaces
            .iter()
            .map(|root| Line::from(root.clone()))
            .collect(),
        View::Guardrails => vec![
            Line::from(format!("Enabled: {}", app.config.guardrails.enabled)),
            Line::from(format!("Sandbox: {}", app.config.guardrails.sandbox)),
            Line::from(format!(
                "Network: {}",
                if app.config.guardrails.allow_network {
                    "allowed"
                } else {
                    "local endpoints only"
                }
            )),
            Line::from(format!(
                "Write approval required: {}",
                app.config.guardrails.require_approval_for_writes
            )),
            Line::from(format!(
                "Max file read bytes: {}",
                app.config.guardrails.max_file_read_bytes
            )),
        ],
        View::Config => vec![
            Line::from(format!("Data dir: {}", app.config.data_dir.display())),
            Line::from(format!("Daemon: {}", app.config.daemon.bind)),
            Line::from(format!("Ollama: {}", app.config.ollama.endpoint)),
            Line::from(format!("Model: {}", app.config.ollama.model)),
        ],
        View::Logs => vec![
            Line::from(format!("Events: {}", app.config.events_dir().display())),
            Line::from("JSONL streams preserve inspectable local provenance."),
        ],
    };

    let paragraph = Paragraph::new(lines)
        .block(Block::default().title(title).borders(Borders::ALL))
        .wrap(Wrap { trim: false });
    frame.render_widget(paragraph, area);
}

fn draw_context(frame: &mut Frame<'_>, app: &TuiApp, area: Rect) {
    let lines = vec![
        Line::from(Span::styled(
            "Local Status",
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(format!("Daemon: {}", app.daemon_health)),
        Line::from(format!("Memory items: {}", app.memories.len())),
        Line::from(format!("Workspace roots: {}", app.config.workspaces.len())),
        Line::from("AI backend: Ollama local-first"),
        Line::from("Cloud fallback: disabled"),
        Line::from(format!("Sandbox: {}", app.config.guardrails.sandbox)),
        Line::from(""),
        Line::from(Span::styled(
            "Policy",
            Style::default()
                .fg(Color::Green)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from("Guardrails enforce sandbox mode before file access."),
        Line::from("Remote network calls are blocked unless enabled."),
    ];
    let paragraph = Paragraph::new(lines)
        .block(Block::default().title(" Context ").borders(Borders::ALL))
        .wrap(Wrap { trim: false });
    frame.render_widget(paragraph, area);
}

fn draw_command_bar(frame: &mut Frame<'_>, app: &TuiApp, area: Rect) {
    let content = match app.input_mode {
        InputMode::Navigate => format!(
            " {} | Tab panes  n new run  / search  m memory  f files  ? help  q quit ",
            app.status
        ),
        InputMode::NewRun => format!(" New goal: {} ", app.input),
        InputMode::Search => format!(" Search memory: {} ", app.input),
    };
    let paragraph = Paragraph::new(content)
        .style(Style::default().fg(Color::White).bg(Color::DarkGray))
        .block(Block::default().borders(Borders::ALL));
    frame.render_widget(paragraph, area);
}

fn draw_help(frame: &mut Frame<'_>, area: Rect) {
    frame.render_widget(Clear, area);
    let help = Paragraph::new(vec![
        Line::from("Radix TUI"),
        Line::from(""),
        Line::from("Tab / Shift+Tab  switch panes"),
        Line::from("j/k or arrows    move selection"),
        Line::from("/                search memory"),
        Line::from("n                draft a new run goal"),
        Line::from("m                memory view"),
        Line::from("f                files view"),
        Line::from("q                quit"),
    ])
    .alignment(Alignment::Left)
    .block(Block::default().title(" Help ").borders(Borders::ALL));
    frame.render_widget(help, area);
}

fn centered_rect(percent_x: u16, percent_y: u16, area: Rect) -> Rect {
    let vertical = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Percentage((100 - percent_y) / 2),
            Constraint::Percentage(percent_y),
            Constraint::Percentage((100 - percent_y) / 2),
        ])
        .split(area);
    Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage((100 - percent_x) / 2),
            Constraint::Percentage(percent_x),
            Constraint::Percentage((100 - percent_x) / 2),
        ])
        .split(vertical[1])[1]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tui_view_switching_updates_nav_index() {
        let temp = tempfile::tempdir().unwrap();
        let mut config = AppConfig::default().unwrap();
        config.data_dir = temp.path().join(".radix");
        config.workspaces = vec![temp.path().to_path_buf()];
        config.ensure_dirs().unwrap();
        let memory = SqliteMemoryStore::open(&config.memory_db_path()).unwrap();
        let mut app = TuiApp::new(config, &memory).unwrap();

        app.set_view(View::Memory);

        assert_eq!(app.selected_view, View::Memory);
        assert_eq!(app.selected_nav, 1);
    }
}
