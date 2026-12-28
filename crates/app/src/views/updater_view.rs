use gpui::{Context, div, prelude::*, px};
use rust_dbeaver_core::LogLevel;

use crate::app_view::{RootView, UpdateModalState};
use crate::assets::{IconName, icon};
use crate::components::{
    modal_backdrop, modal_footer, modal_header, primary_button, secondary_button,
};
use crate::theme::ThemePalette;
use crate::updater::{
    CURRENT_VERSION, InstallOutcome, ReleaseAsset, UpdateCheckOutcome, relaunch_updated_app,
    should_close_after_launch,
};

impl RootView {
    pub(crate) fn check_for_updates_async(&mut self, open_modal: bool, cx: &mut Context<Self>) {
        if open_modal {
            self.update_modal_open = true;
            self.update_state = UpdateModalState::Checking;
            cx.notify();
        }

        let rx = self.bridge.check_for_updates();
        cx.spawn(async move |this, cx| {
            let outcome = rx.await;
            let _ = this.update(cx, |this, cx| {
                match outcome {
                    Ok(Ok(UpdateCheckOutcome::UpdateAvailable {
                        current_version: _,
                        release,
                    })) => {
                        this.state.push_log(
                            LogLevel::Info,
                            "updater",
                            format!("Nova versão disponível: {}", release.tag_name),
                        );
                        this.available_update = Some(release.clone());
                        if open_modal || this.update_modal_open {
                            this.update_state = UpdateModalState::Available(release);
                        }
                    }
                    Ok(Ok(UpdateCheckOutcome::UpToDate {
                        current_version,
                        latest_version,
                    })) => {
                        this.available_update = None;
                        if open_modal || this.update_modal_open {
                            this.update_state = UpdateModalState::UpToDate {
                                current_version,
                                latest_version,
                            };
                        }
                    }
                    Ok(Err(err)) => {
                        if open_modal || this.update_modal_open {
                            this.update_state = UpdateModalState::Error(err.clone());
                        }
                        this.state.push_log(
                            LogLevel::Warning,
                            "updater",
                            format!("Falha ao verificar atualizações: {err}"),
                        );
                    }
                    Err(_) => {
                        if open_modal || this.update_modal_open {
                            this.update_state = UpdateModalState::Error(
                                "Canal de verificação de atualização foi encerrado.".to_string(),
                            );
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Baixa e instala/abre o artefato selecionado do GitHub Releases.
    pub(crate) fn install_update_asset(&mut self, asset: ReleaseAsset, cx: &mut Context<Self>) {
        let asset_name = asset.name.clone();
        self.update_state = UpdateModalState::Downloading(asset_name.clone());
        self.state.push_log(
            LogLevel::Info,
            "updater",
            format!("Baixando atualização: {asset_name}"),
        );
        cx.notify();

        let rx = self.bridge.download_and_install_update(asset);
        cx.spawn(async move |this, cx| {
            let outcome = rx.await;
            let _ = this.update(cx, |this, cx| {
                match outcome {
                    Ok(Ok(install_outcome)) => {
                        this.state.push_log(
                            LogLevel::Info,
                            "updater",
                            format!("Atualização baixada com sucesso: {asset_name}"),
                        );
                        match &install_outcome {
                            InstallOutcome::ReplacedNeedsRestart(path) => {
                                if relaunch_updated_app(Some(path)).is_ok() {
                                    this.persist_session();
                                    cx.quit();
                                    return;
                                }
                            }
                            InstallOutcome::DownloadedAndLaunched(path)
                                if should_close_after_launch(path) =>
                            {
                                this.persist_session();
                                cx.quit();
                                return;
                            }
                            _ => {}
                        }
                        this.update_state = UpdateModalState::Installed(install_outcome);
                    }
                    Ok(Err(err)) => {
                        this.state.push_log(
                            LogLevel::Error,
                            "updater",
                            format!("Erro ao instalar atualização: {err}"),
                        );
                        this.update_state = UpdateModalState::Error(err);
                    }
                    Err(_) => {
                        this.update_state = UpdateModalState::Error(
                            "Falha interna ao aguardar download da atualização.".to_string(),
                        );
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl RootView {
    /// Renderiza o modal de verificação e instalação de atualizações via GitHub Releases.
    pub(crate) fn render_update_modal(
        &self,
        palette: &ThemePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        modal_backdrop("update-modal-backdrop", palette)
            .child(
                div()
                    .w(px(540.0))
                    .rounded(px(8.0))
                    .border_1()
                    .border_color(palette.border)
                    .bg(palette.surface)
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .child(modal_header(
                        IconName::Refresh,
                        palette.primary,
                        "Atualizações",
                        Some(format!("Versão atual: v{CURRENT_VERSION}").into()),
                        palette,
                    ))
                    .child(match &self.update_state {
                        UpdateModalState::Idle | UpdateModalState::Checking => div()
                            .p_5()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(icon(IconName::Refresh, 16.0, palette.primary))
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(palette.text_primary)
                                    .child("Consultando Releases..."),
                            ),
                        UpdateModalState::UpToDate {
                            current_version,
                            latest_version,
                        } => div()
                            .p_5()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(icon(IconName::Play, 15.0, palette.success))
                                    .child(
                                        div()
                                            .text_sm()
                                            .text_color(palette.text_primary)
                                            .child("O KORO - Database Studio já está atualizado!"),
                                    ),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.text_secondary)
                                    .child(format!(
                                        "Versão instalada: v{current_version} • Último release no GitHub: v{latest_version}"
                                    )),
                            ),
                        UpdateModalState::Available(release) => {
                            let release_clone = release.clone();
                            let recommended = release.recommended_asset.clone();
                            div()
                                .p_4()
                                .flex()
                                .flex_col()
                                .gap_3()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .child(
                                            div()
                                                .text_sm()
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .text_color(palette.primary)
                                                .child(release.title.clone()),
                                        )
                                        .child(
                                            div()
                                                .px_2()
                                                .py(px(2.0))
                                                .rounded(px(4.0))
                                                .bg(palette.primary_tint(0.16))
                                                .text_xs()
                                                .text_color(palette.primary)
                                                .child(release.tag_name.clone()),
                                        ),
                                )
                                .child(
                                    div()
                                        .max_h(px(160.0))
                                        .p_3()
                                        .rounded(px(6.0))
                                        .border_1()
                                        .border_color(palette.border)
                                        .bg(palette.background)
                                        .text_xs()
                                        .text_color(palette.text_secondary)
                                        .overflow_hidden()
                                        .child(release.notes.clone()),
                                )
                                .when_some(recommended.clone(), |s, asset| {
                                    let size_mb = asset.size as f64 / (1024.0 * 1024.0);
                                    s.child(
                                        div()
                                            .text_xs()
                                            .text_color(palette.text_primary)
                                            .child(format!(
                                                "Pacote recomendado: {} ({size_mb:.1} MB)",
                                                asset.name
                                            )),
                                    )
                                })
                                .when(recommended.is_none(), |s| {
                                    s.child(
                                        div()
                                            .text_xs()
                                            .text_color(palette.warning)
                                            .child(format!(
                                                "Nenhum pacote automático encontrado para este sistema. Release: {}",
                                                release_clone.html_url
                                            )),
                                    )
                                })
                        }
                        UpdateModalState::Downloading(name) => div()
                            .p_5()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(palette.text_primary)
                                    .child(format!("Baixando {name}...")),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.text_secondary)
                                    .child("Aguarde enquanto o pacote é transferido do Releases."),
                            ),
                        UpdateModalState::Installed(outcome) => {
                            let (title, detail) = match outcome {
                                InstallOutcome::ReplacedNeedsRestart(path) => (
                                    "Atualização aplicada! Reinicie para usar a nova versão.",
                                    format!("Executável atualizado em: {}", path.display()),
                                ),
                                InstallOutcome::DownloadedAndLaunched(path) => (
                                    "Atualização baixada e aberta!",
                                    format!("Arquivo salvo em: {}", path.display()),
                                ),
                                InstallOutcome::DownloadedOnly(path) => (
                                    "Atualização baixada!",
                                    format!("Execute manualmente o arquivo salvo em: {}", path.display()),
                                ),
                            };
                            div()
                                .p_5()
                                .flex()
                                .flex_col()
                                .gap_2()
                                .child(
                                    div()
                                        .text_sm()
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(palette.success)
                                        .child(title),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(palette.text_secondary)
                                        .child(detail),
                                )
                        }
                        UpdateModalState::Error(err) => div()
                            .p_5()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(palette.error)
                                    .child("Não foi possível concluir a atualização"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.text_secondary)
                                    .child(err.clone()),
                            ),
                    })
                    .child(
                        modal_footer(palette)
                            .when(
                                !matches!(
                                    self.update_state,
                                    UpdateModalState::Checking | UpdateModalState::Downloading(_)
                                ),
                                |s| {
                                    s.child(
                                        secondary_button(
                                            "update-recheck-btn",
                                            "Verificar Novamente",
                                            palette,
                                        )
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.check_for_updates_async(true, cx);
                                        })),
                                    )
                                },
                            )
                            .when_some(
                                match &self.update_state {
                                    UpdateModalState::Available(r) => r.recommended_asset.clone(),
                                    _ => None,
                                },
                                |s, asset| {
                                    s.child(
                                        primary_button(
                                            "update-install-btn",
                                            "Baixar e Instalar",
                                            palette,
                                        )
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.install_update_asset(asset.clone(), cx);
                                        })),
                                    )
                                },
                            )
                            .when_some(
                                match &self.update_state {
                                    UpdateModalState::Installed(
                                        InstallOutcome::ReplacedNeedsRestart(p),
                                    ) => Some(p.clone()),
                                    _ => None,
                                },
                                |s, path| {
                                    s.child(
                                        primary_button(
                                            "update-relaunch-btn",
                                            "Reiniciar Agora",
                                            palette,
                                        )
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            match relaunch_updated_app(Some(&path)) {
                                                Ok(()) => {
                                                    this.persist_session();
                                                    cx.quit();
                                                }
                                                Err(err) => {
                                                    this.update_state =
                                                        UpdateModalState::Error(err);
                                                    cx.notify();
                                                }
                                            }
                                        })),
                                    )
                                },
                            )
                            .child(
                                secondary_button("update-close-btn", "Fechar", palette)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.update_modal_open = false;
                                        cx.notify();
                                    })),
                            ),
                    ),
            )
    }
}

// ---------------------------------------------------------------------------
// Fase 6 — Ferramentas Avançadas (EXPLAIN, Monitoramento, ERD, Transfer, Roles)
// ---------------------------------------------------------------------------
