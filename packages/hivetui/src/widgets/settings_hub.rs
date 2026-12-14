use crate::{
    state::{AppState, ModalState, ModelRows, ProviderKeyState, SettingsHubState, SettingsTab},
    term::{AMBER, BG_ELEVATED, CYAN, Canvas, DIM, GREEN, Rect, SECONDARY, Style, WHITE},
    ui::{HitAction, HitMap, MouseRegion},
};

const HUB_Z: i16 = 50; // por encima de todo lo demás

pub fn render(canvas: &mut Canvas, full_area: Rect, state: &mut AppState, register_hits: bool) {
    let ModalState::Settings(hub) = &state.modal else {
        return;
    };

    let modal_w = (full_area.w.saturating_sub(8)).min(100).max(60);
    let modal_h = (full_area.h.saturating_sub(4)).min(30).max(20);
    let modal_x = full_area.x + (full_area.w.saturating_sub(modal_w)) / 2;
    let modal_y = full_area.y + (full_area.h.saturating_sub(modal_h)) / 2;
    let area = Rect {
        x: modal_x,
        y: modal_y,
        w: modal_w,
        h: modal_h,
    };

    canvas.fill_rect(area, ' ', Style::new().bg(BG_ELEVATED));
    canvas.draw_border(area, Style::new().fg(CYAN));
    canvas.print_centered(
        area.x,
        area.y,
        area.w,
        " ⚙  Configuración ",
        Style::new().fg(CYAN).bold(),
    );

    // ── Tabs ──────────────────────────────────────────────────────────────────
    let tab_y = area.y + 1;
    let mut tab_x = area.x + 2;
    for tab in SettingsTab::ALL {
        let is_active = *tab == hub.active_tab;
        let label = if is_active {
            format!("[{}]", tab.label())
        } else {
            format!(" {} ", tab.label())
        };
        let style = if is_active {
            Style::new().fg(AMBER).bold()
        } else {
            Style::new().fg(SECONDARY)
        };
        canvas.print(tab_x, tab_y, &label, style);

        // Registrar hit region del tab
        if register_hits {
            let tab_rect = Rect {
                x: tab_x,
                y: tab_y,
                w: label.len() as u16,
                h: 1,
            };
            state.hit_map.push(MouseRegion::new(
                format!("settings:tab:{}", tab.label()),
                tab_rect,
                HUB_Z,
                HitAction::Custom(format!("settings:tab:{}", tab.label())),
            ));
        }
        tab_x += label.len() as u16 + 2;
    }

    // Separador
    let sep_y = area.y + 2;
    for x in (area.x + 1)..(area.right() - 1) {
        canvas.print(x, sep_y, "─", Style::new().fg(DIM));
    }

    // Área de contenido
    let content_area = Rect {
        x: area.x + 1,
        y: sep_y + 1,
        w: area.w - 2,
        h: area.h.saturating_sub(6),
    };

    if hub.loading {
        canvas.print(
            content_area.x + 2,
            content_area.y + 2,
            "Cargando…",
            Style::new().fg(DIM),
        );
    } else {
        // Ajustar scroll_offset para mantener selected_row visible
        let visible_rows = content_area
            .h
            .saturating_sub(if hub.active_tab == SettingsTab::Models {
                3
            } else if hub.active_tab == SettingsTab::Providers {
                2
            } else {
                1
            }) as usize;
        if let ModalState::Settings(hub) = &mut state.modal {
            hub.keep_selection_visible(visible_rows);
        }
        // El texto del footer se calcula antes del dispatch: los `render_*`
        // reciben `&mut AppState`, y leer el hub después ya no prestaría.
        let footer_hint = {
            let ModalState::Settings(hub) = &state.modal else {
                return;
            };
            match hub.active_tab {
                SettingsTab::Providers => Some(provider_footer_hint(hub)),
                _ => None,
            }
        };
        let ModalState::Settings(hub) = &state.modal else {
            return;
        };
        let settings_tab = hub.active_tab;
        match settings_tab {
            SettingsTab::Providers => render_providers(canvas, content_area, state, register_hits),
            SettingsTab::Models => render_models(canvas, content_area, state, register_hits),
            SettingsTab::Agents => render_agents(canvas, content_area, state, register_hits),
            SettingsTab::Mcp => render_mcp(canvas, content_area, state, register_hits),
            SettingsTab::Skills => render_skills(canvas, content_area, state, register_hits),
            SettingsTab::Github => render_github(canvas, content_area, state, register_hits),
            SettingsTab::Telegram => render_telegram(canvas, content_area, state, register_hits),
        }

        // Footer: atajos + qué hace Enter sobre la fila seleccionada.
        let hint_y = area.bottom().saturating_sub(2);
        canvas.print(area.x + 2, hint_y,
            if settings_tab == SettingsTab::Models {
                "↑↓/clic: elegir · Enter: aplicar a todos los agentes · U: actualizar modelos · P: provider · Esc"
            } else if settings_tab == SettingsTab::Providers {
                "↑↓/clic · Enter configurar/activar · E editar API key · Esc cerrar"
            } else if settings_tab == SettingsTab::Agents {
                "Tab · ↑↓/clic · Enter modelo del agente · Esc cerrar"
            } else { "Tab · ↑↓/clic · A añadir · D eliminar · Enter editar · Esc cerrar" },
            Style::new().fg(DIM));
        if let Some(hint) = footer_hint
            && hint_y > area.y + 3
        {
            canvas.print(
                area.x + 2,
                hint_y - 1,
                &truncate(&hint, area.w.saturating_sub(4) as usize),
                Style::new().fg(SECONDARY),
            );
        }
    }

    // Registrar región del modal completo para capturar clics (evita que pasen al fondo)
    if register_hits {
        state.hit_map.push(MouseRegion::new(
            "settings:backdrop",
            area,
            HUB_Z - 1,
            HitAction::Custom("settings:noop".into()),
        ));
    }
}

fn render_agents(canvas: &mut Canvas, area: Rect, state: &mut AppState, register_hits: bool) {
    let ModalState::Settings(hub) = &state.modal else {
        return;
    };
    canvas.print(area.x, area.y, "Agente", Style::new().fg(DIM));
    canvas.print(area.x + 15, area.y, "Provider/Modelo", Style::new().fg(DIM));
    canvas.print(area.x + 52, area.y, "Permisos", Style::new().fg(DIM));
    let visible = area.h.saturating_sub(1) as usize;
    for (i, agent) in hub
        .agents
        .iter()
        .enumerate()
        .skip(hub.scroll_offset)
        .take(visible)
    {
        let y = area.y + 1 + (i - hub.scroll_offset) as u16;
        let selected = hub.selected_row == i;
        if selected {
            canvas.fill_rect(
                Rect {
                    x: area.x,
                    y,
                    w: area.w,
                    h: 1,
                },
                ' ',
                Style::new().fg(WHITE),
            );
            canvas.print(area.x, y, "▶ ", Style::new().fg(AMBER).bold());
        }
        let style = if selected {
            Style::new().fg(WHITE).bold()
        } else {
            Style::new().fg(SECONDARY)
        };
        let model_name = hub
            .providers
            .iter()
            .find(|p| p.id == agent.provider)
            .map(|p| p.model_name(&agent.model))
            .unwrap_or(&agent.model);
        let provider_model = if agent.provider.is_empty() && agent.model.is_empty() {
            "(el provider global)".to_string()
        } else {
            format!("{} · {}", model_name, agent.provider)
        };
        canvas.print(area.x + 2, y, &truncate(&agent.name, 12), style);
        canvas.print(area.x + 15, y, &truncate(&provider_model, 31), style);
        canvas.print(
            area.x + 52,
            y,
            &truncate(&agent.permission_profile, 16),
            Style::new().fg(DIM),
        );
        if register_hits {
            state.hit_map.push(MouseRegion::new(
                format!("settings:row:{i}"),
                Rect {
                    x: area.x,
                    y,
                    w: area.w,
                    h: 1,
                },
                HUB_Z,
                HitAction::Custom(format!("settings:row:{i}")),
            ));
        }
    }
    draw_scrollbar(canvas, area, hub.scroll_offset, hub.agents.len(), visible);
}

fn render_providers(canvas: &mut Canvas, area: Rect, state: &mut AppState, register_hits: bool) {
    let ModalState::Settings(hub) = &state.modal else {
        return;
    };

    canvas.print(area.x, area.y, "Provider", Style::new().fg(DIM));

    if hub.providers.is_empty() {
        canvas.print(
            area.x + 2,
            area.y + 2,
            "Sin providers. Presiona A para añadir uno.",
            Style::new().fg(DIM),
        );
        return;
    }

    let selected = hub.selected_row;
    let offset = hub.scroll_offset;
    let visible = (area.h.saturating_sub(2)) as usize;
    for (i, p) in hub.providers.iter().enumerate().skip(offset).take(visible) {
        let y = area.y + 1 + (i - offset) as u16;

        let is_sel = selected == i;
        if is_sel {
            canvas.fill_rect(
                Rect {
                    x: area.x,
                    y,
                    w: area.w,
                    h: 1,
                },
                ' ',
                Style::new().fg(WHITE),
            );
            canvas.print(area.x, y, "▶ ", Style::new().fg(AMBER).bold());
        }
        let style = if is_sel {
            Style::new().fg(WHITE).bold()
        } else {
            Style::new().fg(SECONDARY)
        };
        let label = if p.is_active {
            format!("{}  [Activo]", p.name)
        } else {
            p.name.clone()
        };
        // Columna Key: sin ella no hay forma de ver a qué provider le falta la clave.
        let (glyph, glyph_style) = match p.key_state() {
            ProviderKeyState::Ready => ("✓", Style::new().fg(GREEN).bold()),
            ProviderKeyState::Missing => ("?", Style::new().fg(AMBER).bold()),
            ProviderKeyState::BrowserLogin => ("~", Style::new().fg(SECONDARY).bold()),
        };
        canvas.print(
            area.x + 2,
            y,
            &truncate(&label, area.w.saturating_sub(9) as usize),
            if p.is_active {
                Style::new().fg(GREEN).bold()
            } else {
                style
            },
        );
        canvas.print(area.right().saturating_sub(4), y, glyph, glyph_style);

        if register_hits {
            state.hit_map.push(MouseRegion::new(
                format!("settings:row:{i}"),
                Rect {
                    x: area.x,
                    y,
                    w: area.w,
                    h: 1,
                },
                HUB_Z,
                HitAction::Custom(format!("settings:row:{i}")),
            ));
        }
    }
    draw_scrollbar(canvas, area, offset, hub.providers.len(), visible);
    let label = "[ Configurar API key ]";
    let y = area.bottom().saturating_sub(1);
    canvas.print(area.x + 2, y, label, Style::new().fg(AMBER).bold());
    if register_hits {
        state.hit_map.push(MouseRegion::new(
            "settings:edit-provider",
            Rect {
                x: area.x + 2,
                y,
                w: label.len() as u16,
                h: 1,
            },
            HUB_Z,
            HitAction::Custom("settings:edit-provider".into()),
        ));
    }
}

/// Segunda línea del footer del tab Providers: qué va a pasar al pulsar Enter
/// sobre la fila seleccionada. Antes `Enter` mandaba `/provider set <id>` y Bun
/// respondía reabriendo el desplegable con todos los providers.
fn provider_footer_hint(hub: &SettingsHubState) -> String {
    let Some(p) = hub.provider_at(hub.selected_row) else {
        return "Sin providers. A para añadir uno.".to_string();
    };
    match p.key_state() {
        ProviderKeyState::Missing => format!("Enter → {} · te pedirá la API key", p.id),
        ProviderKeyState::BrowserLogin => {
            format!("Enter → {} · login de navegador (sin clave)", p.id)
        }
        ProviderKeyState::Ready if p.is_active => {
            format!("{} · API key guardada · E para modificarla", p.name)
        }
        ProviderKeyState::Ready => format!("Enter → activar {} · E para modificar API key", p.name),
    }
}

fn render_mcp(canvas: &mut Canvas, area: Rect, state: &mut AppState, register_hits: bool) {
    let ModalState::Settings(hub) = &state.modal else {
        return;
    };

    let has_selection = hub.mcp.get(hub.selected_row).is_some();
    let actions = [
        ("add", "[A Añadir]"),
        ("load", "[L Importar JSON]"),
        ("inspect", "[Enter Detalles]"),
        ("test", "[T Probar]"),
        ("toggle", "[Espacio Activar/desactivar]"),
        ("remove", "[D Eliminar]"),
    ];
    let mut x = area.x;
    let mut y = area.y + area.h.saturating_sub(3);
    for (action, label) in actions {
        let width = label.chars().count() as u16;
        if x + width > area.x + area.w {
            x = area.x;
            y += 1;
        }
        let available = action == "add" || action == "load" || has_selection;
        canvas.print(
            x,
            y,
            label,
            Style::new().fg(if available { AMBER } else { DIM }),
        );
        if register_hits && available {
            state.hit_map.push(MouseRegion::new(
                format!("settings:mcp:{action}"),
                Rect {
                    x,
                    y,
                    w: width,
                    h: 1,
                },
                HUB_Z,
                HitAction::Custom(format!("settings:mcp:{action}")),
            ));
        }
        x += width + 1;
    }

    canvas.print(area.x, area.y, "Nombre", Style::new().fg(DIM));
    canvas.print(area.x + 18, area.y, "Endpoint", Style::new().fg(DIM));
    canvas.print(area.x + 42, area.y, "Estado", Style::new().fg(DIM));

    if hub.mcp.is_empty() {
        canvas.print(
            area.x + 2,
            area.y + 2,
            "Sin servidores MCP. Presiona A para añadir.",
            Style::new().fg(DIM),
        );
        return;
    }

    let selected = hub.selected_row;
    let offset = hub.scroll_offset;
    let visible = (area.h.saturating_sub(4)) as usize;
    for (i, m) in hub.mcp.iter().enumerate().skip(offset).take(visible) {
        let y = area.y + 1 + (i - offset) as u16;

        let is_sel = selected == i;
        if is_sel {
            canvas.fill_rect(
                Rect {
                    x: area.x,
                    y,
                    w: area.w,
                    h: 1,
                },
                ' ',
                Style::new().fg(WHITE),
            );
            canvas.print(area.x, y, "▶ ", Style::new().fg(AMBER).bold());
        }
        let style = if is_sel {
            Style::new().fg(WHITE).bold()
        } else {
            Style::new().fg(SECONDARY)
        };
        let endpoint = if m.url.is_empty() { &m.id } else { &m.url };
        canvas.print(area.x + 2, y, &truncate(&m.name, 16), style);
        canvas.print(area.x + 18, y, &truncate(endpoint, 22), style);
        let status_text = if m.enabled { "● activo" } else { "○ off" };
        let status_label = if m.has_headers {
            format!("[H] {}", status_text)
        } else {
            status_text.to_string()
        };
        canvas.print(
            area.x + 42,
            y,
            &status_label,
            if m.enabled {
                Style::new().fg(GREEN)
            } else {
                Style::new().fg(DIM)
            },
        );
        if is_sel {
            canvas.print(area.x + 52, y, "Enter: detalles", Style::new().fg(DIM));
        }

        if register_hits {
            state.hit_map.push(MouseRegion::new(
                format!("settings:row:{i}"),
                Rect {
                    x: area.x,
                    y,
                    w: area.w,
                    h: 1,
                },
                HUB_Z,
                HitAction::Custom(format!("settings:row:{i}")),
            ));
        }
    }
    draw_scrollbar(canvas, area, offset, hub.mcp.len(), visible);
}

fn render_skills(canvas: &mut Canvas, area: Rect, state: &mut AppState, register_hits: bool) {
    let ModalState::Settings(hub) = &state.modal else {
        return;
    };

    let has_selection = hub.skills.get(hub.selected_row).is_some();
    let actions = [
        ("add", "[A Importar skill]"),
        ("info", "[Enter Detalles]"),
        ("toggle", "[Espacio Activar/desactivar]"),
    ];
    let mut x = area.x;
    let mut y = area.y + area.h.saturating_sub(3);
    for (action, label) in actions {
        let width = label.chars().count() as u16;
        if x + width > area.x + area.w {
            x = area.x;
            y += 1;
        }
        let available = action == "add" || has_selection;
        canvas.print(
            x,
            y,
            label,
            Style::new().fg(if available { AMBER } else { DIM }),
        );
        if register_hits && available {
            state.hit_map.push(MouseRegion::new(
                format!("settings:skill:{action}"),
                Rect {
                    x,
                    y,
                    w: width,
                    h: 1,
                },
                HUB_Z,
                HitAction::Custom(format!("settings:skill:{action}")),
            ));
        }
        x += width + 1;
    }
    canvas.print(area.x, area.y, "Nombre", Style::new().fg(DIM));
    canvas.print(area.x + 24, area.y, "Categoría", Style::new().fg(DIM));
    canvas.print(area.x + 40, area.y, "Estado", Style::new().fg(DIM));

    if hub.skills.is_empty() {
        canvas.print(
            area.x + 2,
            area.y + 2,
            "Sin skills configurados.",
            Style::new().fg(DIM),
        );
        return;
    }

    let selected = hub.selected_row;
    let offset = hub.scroll_offset;
    let visible = (area.h.saturating_sub(4)) as usize;
    for (i, s) in hub.skills.iter().enumerate().skip(offset).take(visible) {
        let y = area.y + 1 + (i - offset) as u16;

        let is_sel = selected == i;
        if is_sel {
            canvas.fill_rect(
                Rect {
                    x: area.x,
                    y,
                    w: area.w,
                    h: 1,
                },
                ' ',
                Style::new().fg(WHITE),
            );
            canvas.print(area.x, y, "▶ ", Style::new().fg(AMBER).bold());
        }
        let style = if is_sel {
            Style::new().fg(WHITE).bold()
        } else {
            Style::new().fg(SECONDARY)
        };
        canvas.print(area.x + 2, y, &truncate(&s.name, 22), style);
        canvas.print(area.x + 24, y, &truncate(&s.category, 14), style);
        canvas.print(
            area.x + 40,
            y,
            if s.active { "● on" } else { "○ off" },
            if s.active {
                Style::new().fg(GREEN)
            } else {
                Style::new().fg(DIM)
            },
        );
        canvas.print(area.x + 46, y, "[Space]", Style::new().fg(DIM));

        if register_hits {
            state.hit_map.push(MouseRegion::new(
                format!("settings:row:{i}"),
                Rect {
                    x: area.x,
                    y,
                    w: area.w,
                    h: 1,
                },
                HUB_Z,
                HitAction::Custom(format!("settings:row:{i}")),
            ));
        }
    }
    draw_scrollbar(canvas, area, offset, hub.skills.len(), visible);
}

fn render_models(canvas: &mut Canvas, area: Rect, state: &mut AppState, register_hits: bool) {
    let ModalState::Settings(hub) = &state.modal else {
        return;
    };

    let selected = hub.selected_row;
    let offset = hub.scroll_offset;
    let visible = (area.h.saturating_sub(3)) as usize;

    match hub.model_rows() {
        // Sin provider activo: no hay modelos que ofrecer, se elige provider primero.
        ModelRows::NeedProvider { providers } => {
            canvas.print(area.x, area.y, "Provider", Style::new().fg(DIM));
            canvas.print(area.x + 16, area.y, "Modelo", Style::new().fg(DIM));
            canvas.print(area.x + 52, area.y, "Activo", Style::new().fg(DIM));

            if providers.is_empty() {
                canvas.print(
                    area.x + 2,
                    area.y + 2,
                    "Configura un provider primero (tab Providers).",
                    Style::new().fg(DIM),
                );
                return;
            }

            for (i, p) in providers.iter().enumerate().skip(offset).take(visible) {
                let y = area.y + 1 + (i - offset) as u16;
                let is_sel = selected == i;
                if is_sel {
                    canvas.fill_rect(
                        Rect {
                            x: area.x,
                            y,
                            w: area.w,
                            h: 1,
                        },
                        ' ',
                        Style::new().fg(WHITE),
                    );
                    canvas.print(area.x, y, "▶ ", Style::new().fg(AMBER).bold());
                }
                let style = if is_sel {
                    Style::new().fg(WHITE).bold()
                } else {
                    Style::new().fg(SECONDARY)
                };
                canvas.print(area.x + 2, y, &truncate(&p.id, 14), style);
                canvas.print(area.x + 16, y, &truncate(&p.model, 34), style);
                canvas.print(
                    area.x + 52,
                    y,
                    if p.is_active { "●" } else { "○" },
                    if p.is_active {
                        Style::new().fg(GREEN).bold()
                    } else {
                        Style::new().fg(DIM)
                    },
                );
                register_row_hit(&mut state.hit_map, register_hits, i, area, y);
            }
            draw_scrollbar(canvas, area, offset, providers.len(), visible);
            print_hint(
                canvas,
                area,
                "Elige un provider  ·  P → cambiar de provider",
            );
        }

        // Provider activo: solo sus modelos.
        ModelRows::Models {
            provider_id,
            models,
        } => {
            canvas.print(
                area.x,
                area.y,
                &format!("Modelo · {provider_id}"),
                Style::new().fg(DIM),
            );
            canvas.print(
                area.right().saturating_sub(12),
                area.y,
                "Estado",
                Style::new().fg(DIM),
            );

            let provider = hub.active_provider();
            let id_x = area.x + area.w / 2;
            canvas.print(id_x, area.y, "ID API", Style::new().fg(DIM));
            let total = models.len();
            for (i, m) in models.iter().enumerate().skip(offset).take(visible) {
                let y = area.y + 1 + (i - offset) as u16;
                let is_active = *m
                    == hub
                        .active_provider()
                        .map(|p| p.model.as_str())
                        .unwrap_or("");
                let is_sel = selected == i;
                if is_sel {
                    canvas.fill_rect(
                        Rect {
                            x: area.x,
                            y,
                            w: area.w,
                            h: 1,
                        },
                        ' ',
                        Style::new().fg(WHITE),
                    );
                    canvas.print(area.x, y, "▶ ", Style::new().fg(AMBER).bold());
                }
                if is_active {
                    canvas.print(area.x + 2, y, "●", Style::new().fg(GREEN).bold());
                }
                let style = if is_sel {
                    Style::new().fg(WHITE).bold()
                } else {
                    Style::new().fg(SECONDARY)
                };
                let name = provider.map(|p| p.model_name(m)).unwrap_or(m);
                canvas.print(
                    area.x + 4,
                    y,
                    &truncate(name, (area.w / 2).saturating_sub(5) as usize),
                    style,
                );
                canvas.print(
                    id_x,
                    y,
                    &truncate(m, (area.w - area.w / 2).saturating_sub(13) as usize),
                    Style::new().fg(DIM),
                );
                // Un modelo que el backend está montando muestra su progreso en vez de «Activo».
                let loading = provider
                    .filter(|p| !p.loading_model.is_empty() && p.loading_model == *m)
                    .map(|p| p.loading_text.as_str());
                if let Some(text) = loading {
                    canvas.print(
                        area.right().saturating_sub(12),
                        y,
                        &truncate(text, 12),
                        Style::new().fg(AMBER).bold(),
                    );
                } else if is_active {
                    canvas.print(
                        area.right().saturating_sub(12),
                        y,
                        "Activo",
                        Style::new().fg(GREEN).bold(),
                    );
                }
                register_row_hit(&mut state.hit_map, register_hits, i, area, y);
            }
            draw_scrollbar(canvas, area, offset, total, visible);
            let button_y = area.bottom().saturating_sub(1);
            let button = "[ Confirmar modelo ]";
            canvas.print(area.x + 2, button_y, button, Style::new().fg(AMBER).bold());
            if let Some(model) = models.get(selected) {
                canvas.print(
                    area.x + 2,
                    button_y.saturating_sub(1),
                    &truncate(
                        &format!(
                            "Elegido: {} · {model}",
                            provider.map(|p| p.model_name(model)).unwrap_or(model)
                        ),
                        area.w.saturating_sub(4) as usize,
                    ),
                    Style::new().fg(SECONDARY),
                );
            }
            // El catálogo (modelos y ventanas de contexto) viene del provider: se puede refrescar
            // aquí sin esperar a la sincronización programada.
            let refresh = "[ Actualizar modelos ]";
            let refresh_x = area.x + 2 + button.chars().count() as u16 + 2;
            canvas.print(refresh_x, button_y, refresh, Style::new().fg(AMBER).bold());
            if register_hits {
                if !models.is_empty() {
                    state.hit_map.push(MouseRegion::new(
                        "settings:confirm-model",
                        Rect {
                            x: area.x + 2,
                            y: button_y,
                            w: button.chars().count() as u16,
                            h: 1,
                        },
                        HUB_Z,
                        HitAction::Custom("settings:confirm-model".into()),
                    ));
                }
                state.hit_map.push(MouseRegion::new(
                    "settings:refresh-models",
                    Rect {
                        x: refresh_x,
                        y: button_y,
                        w: refresh.chars().count() as u16,
                        h: 1,
                    },
                    HUB_Z,
                    HitAction::Custom("settings:refresh-models".into()),
                ));
            }
        }
    }
}

/// El hint ocupa la última línea; el área de filas deja esa línea libre.
fn print_hint(canvas: &mut Canvas, area: Rect, text: &str) {
    let hint_y = area.bottom().saturating_sub(1);
    canvas.print(area.x + 2, hint_y, text, Style::new().fg(DIM));
}

/// Registra el hit de una fila. Toma solo el `hit_map` (no `&mut AppState`) para
/// no pelear con el préstamo inmutable de `state.modal` que sigue vivo en el bucle.
fn register_row_hit(hit_map: &mut HitMap, register_hits: bool, i: usize, area: Rect, y: u16) {
    if !register_hits {
        return;
    }
    hit_map.push(MouseRegion::new(
        format!("settings:row:{i}"),
        Rect {
            x: area.x,
            y,
            w: area.w,
            h: 1,
        },
        HUB_Z,
        HitAction::Custom(format!("settings:row:{i}")),
    ));
}

fn render_github(canvas: &mut Canvas, area: Rect, state: &mut AppState, register_hits: bool) {
    let ModalState::Settings(hub) = &state.modal else {
        return;
    };
    let (label, style) = if hub.github_connected {
        ("● Conectado", Style::new().fg(GREEN).bold())
    } else {
        ("○ Sin conectar", Style::new().fg(DIM))
    };
    canvas.print(
        area.x + 2,
        area.y + 1,
        "Estado:",
        Style::new().fg(SECONDARY),
    );
    canvas.print(area.x + 10, area.y + 1, label, style);
    if let Some(repo) = &hub.github_repo {
        canvas.print(area.x + 2, area.y + 2, "Repo:", Style::new().fg(SECONDARY));
        canvas.print(area.x + 10, area.y + 2, repo, Style::new().fg(WHITE));
    }
    let selected = hub.selected_row;
    let connected = hub.github_connected;
    let actions = [
        if connected {
            "Modificar token de GitHub"
        } else {
            "Conectar GitHub"
        },
        "Consultar estado",
        "Consultar usuario autenticado",
        "Vincular / cambiar repositorio",
        "Desconectar GitHub",
    ];
    for (i, label) in actions.iter().enumerate() {
        let y = area.y + 4 + i as u16;
        let style = if i == selected {
            Style::new().fg(AMBER).bold()
        } else {
            Style::new().fg(WHITE)
        };
        canvas.print(
            area.x + 2,
            y,
            &format!("{} {}", if i == selected { "▶" } else { " " }, label),
            style,
        );
        register_row_hit(&mut state.hit_map, register_hits, i, area, y);
    }
    canvas.print(
        area.x + 2,
        area.y + 10,
        "↑↓ / clic elegir · Enter ejecutar · A conectar",
        Style::new().fg(DIM),
    );
}

fn render_telegram(canvas: &mut Canvas, area: Rect, state: &mut AppState, register_hits: bool) {
    let ModalState::Settings(hub) = &state.modal else {
        return;
    };
    let (label, style) = if hub.telegram_active {
        ("● Bot activo", Style::new().fg(GREEN).bold())
    } else {
        ("○ Sin conectar", Style::new().fg(DIM))
    };
    canvas.print(
        area.x + 2,
        area.y + 1,
        "Estado:",
        Style::new().fg(SECONDARY),
    );
    canvas.print(area.x + 10, area.y + 1, label, style);
    let selected = hub.selected_row;
    let actions = [
        "Conectar Telegram",
        "Editar configuración del bot",
        "Consultar estado",
        "Desconectar Telegram",
    ];
    for (i, label) in actions.iter().enumerate() {
        let y = area.y + 4 + i as u16;
        let style = if i == selected {
            Style::new().fg(AMBER).bold()
        } else {
            Style::new().fg(WHITE)
        };
        canvas.print(
            area.x + 2,
            y,
            &format!("{} {}", if i == selected { "▶" } else { " " }, label),
            style,
        );
        register_row_hit(&mut state.hit_map, register_hits, i, area, y);
    }
    canvas.print(
        area.x + 2,
        area.y + 10,
        "↑↓ / clic elegir · Enter ejecutar · A conectar",
        Style::new().fg(DIM),
    );
}

fn draw_scrollbar(canvas: &mut Canvas, area: Rect, offset: usize, total: usize, visible: usize) {
    if total <= visible {
        return;
    }
    let track_top = area.y + 1;
    let track_bottom = area.bottom().saturating_sub(1);
    let track_h = track_bottom.saturating_sub(track_top) as usize;
    if track_h == 0 {
        return;
    }
    let max_scroll = total.saturating_sub(visible);
    let thumb_y = track_top + (offset.saturating_mul(track_h) / max_scroll.max(1)) as u16;
    let thumb_y = thumb_y.min(track_bottom);
    for y in track_top..=track_bottom {
        let s = if y == thumb_y { "█" } else { "│" };
        canvas.print(area.right().saturating_sub(1), y, s, Style::new().fg(DIM));
    }
}

fn truncate(s: &str, max: usize) -> String {
    crate::ui::ellipsize_cells(s, max)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_labels_truncate_by_cells_without_splitting_utf8() {
        assert_eq!(truncate("éééé", 4), "éééé");
        assert_eq!(truncate("你好世界", 4), "你…");
        assert_eq!(truncate("abc", 0), "");
    }
}
