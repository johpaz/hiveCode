use crate::{
    state::{AppState, HarnessHealth},
    term::{
        AMBER, AMBER_BRIGHT, AMBER_DIM, BG_MAIN, BG_PANEL, BLUE, Canvas, Cell, Color, DIM, GREEN,
        RED, Rect, SECONDARY, Style, WHITE, YELLOW,
    },
    ui::text::{cell_width, ellipsize_cells, truncate_cells},
};

// ── BeeMascot — pixel grid estático (igual que en el diseño JSX) ──────────────
//
// G array del diseño:
//   A = bee-body  (#C68A12)
//   D = bee-stripe (#6B4506)
//   W = bee-wing   (#1F6E78)
//   0 = transparente

const BEE_COLS: u16 = 13;
const PX: u16 = 2; // cada pixel = 2 chars → ancho total 13×2 = 26

const BEE_BODY: Color = Color::Rgb {
    r: 198,
    g: 138,
    b: 18,
};
const BEE_STRIPE: Color = Color::Rgb {
    r: 107,
    g: 69,
    b: 6,
};
const BEE_WING: Color = Color::Rgb {
    r: 31,
    g: 110,
    b: 120,
};

// Grid estático — frame único, sin aleteo (igual que el diseño)
const BEE_GRID: [[u8; 13]; 7] = [
    [0, 3, 3, 0, 1, 1, 1, 1, 1, 0, 3, 3, 0],
    [0, 3, 3, 0, 1, 1, 1, 1, 1, 0, 3, 3, 0],
    [0, 3, 3, 0, 2, 2, 2, 2, 2, 0, 3, 3, 0],
    [0, 0, 0, 0, 1, 1, 1, 1, 1, 0, 0, 0, 0],
    [0, 0, 0, 0, 2, 2, 2, 2, 2, 0, 0, 0, 0],
    [0, 0, 0, 0, 1, 1, 1, 1, 1, 0, 0, 0, 0],
    [0, 0, 0, 0, 0, 1, 1, 1, 0, 0, 0, 0, 0],
];

fn pixel_color(v: u8) -> Option<Color> {
    match v {
        1 => Some(BEE_BODY),
        2 => Some(BEE_STRIPE),
        3 => Some(BEE_WING),
        _ => None,
    }
}

/// Dibuja la BeeMascot exactamente como en el diseño.
/// `slow_tick` (0-29 @ 120ms) controla el bob lento: 0-14 = arriba, 15-29 = abajo.
/// Ciclo completo = 30 × 120ms = 3.6s — igual que `animation: bee-bob 3.6s`.
fn draw_bee(canvas: &mut Canvas, x: u16, y: u16, slow_tick: u16) {
    let total_w = BEE_COLS * PX; // 26

    // Bob vertical: 0-14 → posición normal; 15-29 → 1 fila abajo
    let bob: u16 = if slow_tick < 15 { 0 } else { 1 };
    let bee_y = y + bob;

    // Antenas + cara (texto estático del diseño):
    //   \       /
    //    \     /
    //     \   /
    //    ( o o )
    let antenna_lines = ["  \\       /  ", "   \\     /   ", "    \\   /    "];
    for (i, line) in antenna_lines.iter().enumerate() {
        let ax = x + (total_w.saturating_sub(line.chars().count() as u16)) / 2;
        canvas.print(ax, bee_y + i as u16, line, Style::new().fg(DIM));
    }

    // Cara: ( o o )
    let face = "( o o )";
    let face_x = x + (total_w.saturating_sub(face.chars().count() as u16)) / 2;
    let face_y = bee_y + 3;
    let paren_style = Style::new().fg(BEE_BODY);
    let eyes_style = Style::new().fg(WHITE).bold();
    canvas.print(face_x, face_y, "(", paren_style);
    canvas.print(face_x + 1, face_y, " o o ", eyes_style);
    canvas.print(face_x + 6, face_y, ")", paren_style);

    // Pixel grid (debajo de 3 antenas + 1 cara)
    let grid_y = bee_y + 4;
    for (ri, row) in BEE_GRID.iter().enumerate() {
        for (ci, &v) in row.iter().enumerate() {
            if let Some(color) = pixel_color(v) {
                let cx = x + (ci as u16) * PX;
                let cy = grid_y + ri as u16;
                for dx in 0..PX {
                    canvas.put(cx + dx, cy, Cell::new(' ', Style::new().bg(color)));
                }
            }
        }
    }

    // Stinger (▼ ▼ ▼) centrado bajo el grid
    let sting = "▼ ▼ ▼";
    let sting_x = x + (total_w.saturating_sub(sting.chars().count() as u16)) / 2;
    canvas.print(
        sting_x,
        grid_y + 7,
        sting,
        Style::new().fg(AMBER_BRIGHT).bold(),
    );
}

// ── Panel derecho — fiel al diseño ───────────────────────────────────────────

/// Dibuja el lado derecho del welcome: título, plataforma y separador.
fn draw_right_base(canvas: &mut Canvas, x: u16, y: u16, _w: u16, version: &str) -> u16 {
    let mut row = y;

    canvas.print(x, row, "hiveCode", Style::new().fg(AMBER_BRIGHT).bold());
    canvas.print(x + 10, row, &format!("v{version}"), Style::new().fg(DIM));
    row += 1;

    canvas.print(
        x,
        row,
        "Gateway local-first de agentes de código",
        Style::new().fg(WHITE),
    );
    row += 1;

    canvas.print(x, row, "local-first", Style::new().fg(SECONDARY));
    canvas.print(x + 11, row, " · ", Style::new().fg(DIM));
    canvas.print(x + 14, row, "rust", Style::new().fg(WHITE));
    canvas.print(
        x + 18,
        row,
        " · HiveDB · blackboard",
        Style::new().fg(SECONDARY),
    );
    row += 1;

    canvas.print(x, row, "@johpaz", Style::new().fg(SECONDARY));
    row += 1;

    row += 1;
    draw_section_rule(canvas, x, row, _w, "BOOT");
    row += 2;

    row
}

/// Boot lines dinámicas — reflejan el estado real recibido vía IPC y persistido en HiveDB.
/// The last 8 chars of a session id — the part that is random.
///
/// A UUIDv7 leads with a millisecond timestamp, so the first 8 chars are shared
/// by every session started inside the same ~65s window. This matches the short
/// id the `/session` picker shows and accepts.
fn short_session_id(id: &str) -> String {
    let chars: Vec<char> = id.chars().collect();
    chars[chars.len().saturating_sub(8)..].iter().collect()
}

fn draw_boot_lines(canvas: &mut Canvas, x: u16, y: u16, w: u16, state: &AppState) -> u16 {
    let mut row = y;

    let worker_count = state.workers.workers.len();
    let has_session = !state.session.session_id.is_empty();
    let provider = state.session.coordinator_provider();
    let provider_label = if provider.trim().is_empty() {
        "sin provider"
    } else {
        provider
    };
    let model_label = if state.session.coordinator_model().trim().is_empty() {
        "modelo pendiente"
    } else {
        state.session.coordinator_model()
    };

    // Cada línea: (tag_pad, texto, es_last, ok_si_true)
    let load_txt = if worker_count > 0 {
        format!("{worker_count} workers · bee · planner · scout · builder · verifier · spider")
    } else {
        "iniciando workers...".to_string()
    };
    let db_txt = if has_session {
        // The tail, not the head — see `short_session_id`.
        format!(
            "HiveDB · sesión {}",
            short_session_id(&state.session.session_id)
        )
    } else {
        "HiveDB · blackboard".to_string()
    };
    let mode_txt = format!(
        "{} · modo {} · {} · {}",
        state.harness.health_label(provider, state.running),
        state.session.mode.label(),
        provider_label,
        model_label
    );
    let task_txt = state.harness.task_label();
    let workspace_txt = state.harness.workspace_label();
    let activity_txt = state.harness.activity_label();
    let ipc_txt = state.harness.event_label();

    let lines: &[(&str, String, bool, bool)] = &[
        ("load ", load_txt, false, worker_count > 0),
        ("db   ", db_txt, false, has_session),
        ("mode ", mode_txt, false, !provider.trim().is_empty()),
        (
            "task ",
            task_txt,
            false,
            state.harness.active_task_id.is_some(),
        ),
        (
            "work ",
            workspace_txt,
            false,
            state.harness.active_workspace_status.is_some(),
        ),
        (
            "agent",
            activity_txt,
            false,
            state.harness.last_agent.is_some(),
        ),
        ("ipc  ", ipc_txt, true, state.harness.event_count > 0),
    ];

    for (tag, text, is_last, ok) in lines {
        let bracket_tag = format!("[{tag}]");
        let tag_style = if *ok {
            Style::new().fg(AMBER)
        } else {
            Style::new().fg(DIM)
        };
        canvas.print(x, row, &bracket_tag, tag_style);
        let tag_w = bracket_tag.chars().count() as u16;
        let msg_x = x + tag_w + 1;
        let max_msg = w.saturating_sub(tag_w + 1 + 4) as usize;
        let shown = ellipsize_cells(text, max_msg);
        let msg_style = if *ok {
            Style::new().fg(SECONDARY)
        } else {
            Style::new().fg(DIM)
        };
        canvas.print(msg_x, row, &shown, msg_style);
        if *is_last {
            canvas.print(
                msg_x + shown.chars().count() as u16 + 1,
                row,
                "▌",
                Style::new().fg(AMBER_BRIGHT),
            );
        } else if *ok {
            let ok_x = (x + w).saturating_sub(3);
            canvas.print(ok_x, row, "OK", Style::new().fg(GREEN).bold());
        }
        row += 1;
    }

    row
}

/// Comandos de entrada compactos.
fn draw_hints(canvas: &mut Canvas, x: u16, y: u16, w: u16) -> u16 {
    let mut row = y + 1; // pequeño gap

    draw_section_rule(canvas, x, row, w, "COMANDOS");
    row += 2;

    let hints: &[(&str, &str)] = &[
        ("enter", " entrar al workspace"),
        ("/provider add", " configurar IA"),
        ("/layout plan|code|review", " cambiar vista"),
    ];

    for (key, desc) in hints {
        let kw = key.chars().count() as u16;
        canvas.print(x, row, "▸", Style::new().fg(AMBER));
        canvas.print(x + 2, row, key, Style::new().fg(AMBER));
        let avail = w.saturating_sub(kw + 1) as usize;
        let shown: String = desc.chars().take(avail).collect();
        canvas.print(x + 3 + kw, row, &shown, Style::new().fg(DIM));
        row += 1;
    }

    row
}

fn draw_right_with_provider(canvas: &mut Canvas, x: u16, y: u16, w: u16, state: &AppState) -> u16 {
    let row = draw_right_base(canvas, x, y, w, &state.session.version);
    let row = draw_boot_lines(canvas, x, row, w, state);
    draw_hints(canvas, x, row, w)
}

fn draw_right_no_provider(canvas: &mut Canvas, x: u16, y: u16, w: u16, state: &AppState) -> u16 {
    let mut row = draw_right_base(canvas, x, y, w, &state.session.version);

    canvas.print(
        x,
        row,
        "⚠  Sin provider de IA configurado",
        Style::new().fg(YELLOW).bold(),
    );
    row += 1;
    canvas.print(
        x,
        row,
        "   Configura un provider para activar el gateway.",
        Style::new().fg(SECONDARY),
    );
    row += 2;

    draw_section_rule(canvas, x, row, w, "SETUP");
    row += 2;
    row += 1;
    // F2 abre el hub: es el camino corto, con la clave en el mismo sitio.
    canvas.print(x, row, "  F2", Style::new().fg(AMBER_BRIGHT).bold());
    canvas.print(
        x + 15,
        row,
        "  elegir provider e introducir su API key",
        Style::new().fg(DIM),
    );
    row += 1;
    canvas.print(x, row, "  /provider add", Style::new().fg(AMBER));
    canvas.print(
        x + 16,
        row,
        "  dar de alta un provider nuevo",
        Style::new().fg(DIM),
    );
    row += 1;
    canvas.print(x, row, "  /provider list", Style::new().fg(AMBER));
    canvas.print(
        x + 16,
        row,
        "  ver providers y su modelo activo",
        Style::new().fg(DIM),
    );
    row += 2;

    canvas.print(
        x,
        row,
        "Escribe el comando y pulsa Enter",
        Style::new().fg(SECONDARY),
    );
    row += 2;

    draw_boot_lines(canvas, x, row, w, state)
}

// ── Chrome del welcome ───────────────────────────────────────────────────────

fn draw_section_rule(canvas: &mut Canvas, x: u16, y: u16, w: u16, label: &str) {
    if w == 0 {
        return;
    }
    let prefix = format!("⬡ {label} ");
    let prefix_w = cell_width(&prefix) as u16;
    let line_w = w.saturating_sub(prefix_w + 2) as usize;
    canvas.print(x, y, &prefix, Style::new().fg(AMBER).bold());
    if line_w > 0 {
        canvas.print(
            x + prefix_w,
            y,
            &"─".repeat(line_w),
            Style::new().fg(AMBER_DIM),
        );
    }
}

fn draw_top_chrome(canvas: &mut Canvas, area: Rect, state: &AppState) {
    if area.h == 0 {
        return;
    }
    let chrome_h = area.h.min(2);
    canvas.fill_rect(
        Rect::new(area.x, area.y, area.w, chrome_h),
        ' ',
        Style::new().bg(BG_PANEL),
    );

    let title = "⬡ hiveCode";
    canvas.print(
        area.x + 2,
        area.y,
        title,
        Style::new().fg(AMBER_BRIGHT).bg(BG_PANEL).bold(),
    );

    let mut x = area.x + 2 + cell_width(title) as u16 + 3;
    let mode = format!("{} mode", state.session.mode.label());
    canvas.print(x, area.y, &mode, Style::new().fg(SECONDARY).bg(BG_PANEL));
    x += cell_width(&mode) as u16 + 3;

    let workers = format!("{} workers", state.workers.workers.len());
    canvas.print(x, area.y, &workers, Style::new().fg(DIM).bg(BG_PANEL));

    let right = if state.session.coordinator_provider().is_empty() {
        "sin provider".to_string()
    } else if state.session.coordinator_model().is_empty() {
        state.session.coordinator_provider().to_string()
    } else {
        format!(
            "{} · {}",
            state.session.coordinator_provider(),
            state.session.coordinator_model()
        )
    };
    let right = truncate_cells(&right, area.w.saturating_sub(44) as usize);
    let right_x = area.right().saturating_sub(cell_width(&right) as u16 + 2);
    if right_x > x + 2 {
        canvas.print(right_x, area.y, &right, Style::new().fg(DIM).bg(BG_PANEL));
    }

    if chrome_h > 1 {
        canvas.print(
            area.x,
            area.y + 1,
            &"─".repeat(area.w as usize),
            Style::new().fg(AMBER_DIM).bg(BG_PANEL),
        );
    }
}

fn draw_footer_prompt(canvas: &mut Canvas, area: Rect, state: &AppState) {
    if area.h == 0 {
        return;
    }
    let y = area.bottom().saturating_sub(1);
    canvas.fill_rect(
        Rect::new(area.x, y, area.w, 1),
        ' ',
        Style::new().bg(BG_PANEL),
    );

    let health = state
        .harness
        .health_label(state.session.coordinator_provider(), state.running);
    let left = format!("⬡ {health}");
    canvas.print(
        area.x + 2,
        y,
        &left,
        Style::new().fg(status_color(state)).bg(BG_PANEL).bold(),
    );

    let prompt = "Enter iniciar · /welcome volver · 1-4 cambiar pestaña · Esc cerrar";
    let prompt = truncate_cells(prompt, area.w.saturating_sub(28) as usize);
    let prompt_x = area.right().saturating_sub(cell_width(&prompt) as u16 + 2);
    if prompt_x > area.x + 2 + cell_width(&left) as u16 + 2 {
        canvas.print(prompt_x, y, &prompt, Style::new().fg(DIM).bg(BG_PANEL));
    }
}

fn status_color(state: &AppState) -> Color {
    match state
        .harness
        .health(state.session.coordinator_provider(), state.running)
    {
        HarnessHealth::MissingProvider => YELLOW,
        HarnessHealth::Starting => AMBER,
        HarnessHealth::Running => BLUE,
        HarnessHealth::Approval => YELLOW,
        HarnessHealth::Error => RED,
        HarnessHealth::Ready => GREEN,
    }
}

fn draw_left_identity(canvas: &mut Canvas, area: Rect, state: &AppState) {
    if area.w == 0 || area.h == 0 {
        return;
    }

    let bee_w = BEE_COLS * PX;
    let bee_h = 13u16;
    if area.w >= bee_w && area.h >= bee_h {
        let bee_x = area.x + area.w.saturating_sub(bee_w) / 2;
        let bee_y = area.y + area.h.saturating_sub(bee_h + 6) / 2;
        draw_bee(canvas, bee_x, bee_y, state.slow_tick);

        let mut row = (bee_y + bee_h + 1).min(area.bottom().saturating_sub(4));
        draw_centered(
            canvas,
            area.x,
            row,
            area.w,
            "AGENT GATEWAY",
            Style::new().fg(AMBER).bold(),
        );
        row += 1;
        draw_centered(
            canvas,
            area.x,
            row,
            area.w,
            "plan · approval · auto",
            Style::new().fg(SECONDARY),
        );
        row += 2;
        draw_centered(
            canvas,
            area.x,
            row,
            area.w,
            state
                .harness
                .health_label(state.session.coordinator_provider(), state.running),
            Style::new().fg(status_color(state)).bold(),
        );
    }
}

fn draw_centered(canvas: &mut Canvas, x: u16, y: u16, w: u16, text: &str, style: Style) {
    let shown = truncate_cells(text, w as usize);
    let text_w = cell_width(&shown) as u16;
    let tx = x + w.saturating_sub(text_w) / 2;
    canvas.print(tx, y, &shown, style);
}

fn draw_vertical_rule(canvas: &mut Canvas, x: u16, y: u16, h: u16) {
    for row in y..y.saturating_add(h) {
        canvas.print(x, row, "│", Style::new().fg(AMBER_DIM));
    }
}

fn draw_compact(canvas: &mut Canvas, area: Rect, state: &AppState) {
    let bee_w = BEE_COLS * PX;
    let bee_y = area.y + 1;
    if area.w >= bee_w && area.h >= 16 {
        let bee_x = area.x + area.w.saturating_sub(bee_w) / 2;
        draw_bee(canvas, bee_x, bee_y, state.slow_tick);
    }

    let mut row = area.y + 15.min(area.h.saturating_sub(1));
    draw_centered(
        canvas,
        area.x,
        row,
        area.w,
        "hiveCode",
        Style::new().fg(AMBER_BRIGHT).bold(),
    );
    row += 1;
    draw_centered(
        canvas,
        area.x,
        row,
        area.w,
        state
            .harness
            .health_label(state.session.coordinator_provider(), state.running),
        Style::new().fg(status_color(state)).bold(),
    );
    row += 2;

    let x = area.x + 2;
    let w = area.w.saturating_sub(4);
    if row < area.bottom() {
        let _ = draw_boot_lines(canvas, x, row, w, state);
    }
}

// ── Punto de entrada ──────────────────────────────────────────────────────────

pub fn render(canvas: &mut Canvas, area: Rect, state: &AppState) {
    // Overlay opaco con bg-main (#0D0B07) — cubre todo lo que está debajo
    canvas.fill_rect(area, ' ', Style::new().bg(BG_MAIN));
    draw_top_chrome(canvas, area, state);
    draw_footer_prompt(canvas, area, state);

    if area.h <= 5 {
        return;
    }

    let content = Rect::new(
        area.x + 2,
        area.y + 3,
        area.w.saturating_sub(4),
        area.h.saturating_sub(5),
    );

    if content.w < 82 || content.h < 24 {
        canvas.with_clip(content, |canvas| draw_compact(canvas, content, state));
        return;
    }

    let left_w = ((content.w as u32 * 34) / 100).clamp(30, 42) as u16;
    let divider_x = content.x + left_w + 1;
    let right_x = divider_x + 3;
    let right_w = content.right().saturating_sub(right_x);
    let right_y = content.y + content.h.saturating_sub(24) / 2;

    canvas.with_clip(content, |canvas| {
        draw_left_identity(
            canvas,
            Rect::new(content.x, content.y, left_w, content.h),
            state,
        );
        draw_vertical_rule(canvas, divider_x, content.y, content.h);

        if state.session.coordinator_provider().is_empty() {
            draw_right_no_provider(canvas, right_x, right_y, right_w, state);
        } else {
            draw_right_with_provider(canvas, right_x, right_y, right_w, state);
        }
    });
}

// ── Helpers públicos ──────────────────────────────────────────────────────────

/// Agent colour. Delegates to `Theme::worker`, the single role → colour table.
pub fn worker_color(name: &str) -> Color {
    crate::ui::Theme::worker(name)
}
