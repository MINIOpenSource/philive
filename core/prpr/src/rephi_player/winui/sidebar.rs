use super::super::*;
#[allow(unused_imports)]
use crate::winui::*;

impl RephiPlayerScene {
    pub(super) fn draw_sidebar_winui(
        &mut self,
        ui: &mut Ui,
        ctx: &StudioCtx,
        sx: f32,
        sy: f32,
        sw: f32,
        sh: f32,
    ) {
        fluent_card(
            ctx,
            ui,
            sx,
            sy,
            sw,
            sh,
            8.0,
            WinUiTheme::LAYER_DEFAULT,
            WinUiTheme::STROKE_SURFACE,
            false,
        );

        let pad = 12.0;
        let ix = sx + pad;
        let iw = sw - pad * 2.0;
        let mut y = sy + 12.0;

        // CommandBar action row: 打开 / 选谱面 / 刷新
        let bw3 = (iw - 12.0) / 3.0;
        if fluent_button(ctx, ui, ix, y, bw3, 28.0, crate::stl!("open"), WinBtnStyle::Accent, true, 11.4, false)
        {
            self.focus = FocusField::None;
            #[cfg(not(any(target_os = "android", target_os = "ios", target_env = "ohos")))]
            if let Some(p) = rfd::FileDialog::new()
                .add_filter("PhiLive Replay", &["rephi"])
                .pick_file()
            {
                self.open_rephi(p);
                self.refresh_library();
            }
        }
        if fluent_button(
            ctx,
            ui,
            ix + bw3 + 6.0,
            y,
            bw3,
            28.0,
            crate::stl!("chart"),
            if self.chart_override.is_some() {
                WinBtnStyle::Toggled
            } else {
                WinBtnStyle::Standard
            },
            true,
            11.2,
            false,
        ) {
            self.focus = FocusField::None;
            #[cfg(not(any(target_os = "android", target_os = "ios", target_env = "ohos")))]
            if let Some(p) = rfd::FileDialog::new()
                .add_filter("Chart", &["pez", "zip"])
                .pick_file()
            {
                self.chart_override = Some(p);
                if let Some(cur) = self.active_path.clone() {
                    self.open_rephi(cur);
                }
            }
        }
        if fluent_button(
            ctx,
            ui,
            ix + (bw3 + 6.0) * 2.0,
            y,
            bw3,
            28.0,
            crate::stl!("refresh"),
            WinBtnStyle::Standard,
            true,
            11.2,
            false,
        ) {
            self.refresh_library();
        }
        y += 36.0;

        // WinUI 3 AutoSuggestBox (Search Input)
        let search_h = 30.0;
        let is_search_focused = self.focus == FocusField::Search;
        let clear_w = if !self.search_query.is_empty() { 26.0 } else { 0.0 };
        let clear_hov = clear_w > 0.0 && ctx.hovered(ix + iw - clear_w, y, clear_w, search_h);
        let search_hov = ctx.hovered(ix, y, iw - clear_w, search_h);

        fluent_textbox_frame(ctx, ui, ix, y, iw, search_h, is_search_focused, search_hov);
        if ctx.clicked {
            if clear_hov {
                self.search_query.clear();
                self.list_scroll = 0.0;
            } else if search_hov {
                self.focus = FocusField::Search;
            } else if is_search_focused {
                self.focus = FocusField::None;
            }
        }

        let (disp_q, q_col) = if self.search_query.is_empty() && !is_search_focused {
            (crate::stl!("search-title-level-hash").to_string(), WinUiTheme::TEXT_TERTIARY)
        } else if is_search_focused {
            (format!("{}|", self.search_query), WinUiTheme::TEXT_PRIMARY)
        } else {
            (self.search_query.clone(), WinUiTheme::TEXT_PRIMARY)
        };
        ui.text(disp_q)
            .pos(ctx.ux(ix + 10.0), ctx.uy(y + search_h * 0.5))
            .anchor(0.0, 0.5)
            .no_baseline()
            .max_width(ctx.us(iw - clear_w - 20.0))
            .size(ctx.tsz(11.4))
            .color(q_col)
            .draw();
        if clear_w > 0.0 {
            if clear_hov {
                fill_round(
                    ctx,
                    ui,
                    ix + iw - clear_w + 3.0,
                    y + 4.0,
                    clear_w - 6.0,
                    search_h - 8.0,
                    4.0,
                    WinUiTheme::SUBTLE_HOVER,
                );
            }
            ctx.diag_cross(
                ui,
                ix + iw - clear_w * 0.5,
                y + search_h * 0.5,
                3.6,
                1.25,
                if clear_hov {
                    WinUiTheme::TEXT_PRIMARY
                } else {
                    WinUiTheme::TEXT_TERTIARY
                },
            );
        }
        y += search_h + 8.0;

        // WinUI 3 SelectorBar filter tabs
        let cur_flt = match self.list_filter {
            ListFilter::All => 0,
            ListFilter::HasErrors => 1,
            ListFilter::Playable => 2,
        };
        if let Some(new_idx) = fluent_segmented(
            ctx,
            ui,
            ix,
            y,
            iw,
            28.0,
            &[crate::stl!("all"), crate::stl!("has-misses"), crate::stl!("ready-2")],
            cur_flt,
            10.6,
        ) {
            self.list_filter = match new_idx {
                1 => ListFilter::HasErrors,
                2 => ListFilter::Playable,
                _ => ListFilter::All,
            };
            self.list_scroll = 0.0;
        }
        y += 36.0;

        let filtered: Vec<RephiInspectInfo> =
            filter_rephi_entries_ex(&self.entries, &self.search_query, self.list_filter)
                .into_iter()
                .cloned()
                .collect();
        fluent_section_header(
            ctx,
            ui,
            ix,
            y + 5.0,
            iw,
            crate::stl!("replays"),
            &format!("{}/{}", filtered.len(), self.entries.len()),
        );
        y += 19.0;

        let list_x = ix;
        let list_y = y;
        let list_w = iw;
        let list_h = (sy + sh - list_y - 10.0).max(40.0);
        let row_h = 60.0;
        let row_step = 66.0;
        let content_h = filtered.len() as f32 * row_step;
        let max_scroll = (content_h - list_h).max(0.0);

        let sb_w = 8.0;
        let sb_x = list_x + list_w - sb_w;
        let in_list = ctx.hovered(sx, list_y, sw, list_h);
        let in_sb = max_scroll > 0.0 && ctx.hovered(sb_x - 3.0, list_y, sb_w + 6.0, list_h);

        if max_scroll > 0.0 {
            let thumb_h = ((list_h / content_h) * list_h).clamp(28.0, list_h);
            let thumb_y = list_y + (self.list_scroll / max_scroll) * (list_h - thumb_h);
            if in_sb && ctx.clicked {
                self.focus = FocusField::None;
                if ctx.my >= thumb_y && ctx.my <= thumb_y + thumb_h {
                    self.list_dragging_scrollbar = true;
                    self.list_scroll_drag_offset = ctx.my - thumb_y;
                } else {
                    let ratio = ((ctx.my - list_y - thumb_h * 0.5) / (list_h - thumb_h).max(1.0))
                        .clamp(0.0, 1.0);
                    self.list_scroll = ratio * max_scroll;
                    self.list_dragging_scrollbar = true;
                    self.list_scroll_drag_offset = thumb_h * 0.5;
                }
            }
            if !ctx.down {
                self.list_dragging_scrollbar = false;
            }
            if self.list_dragging_scrollbar {
                let ratio = ((ctx.my - list_y - self.list_scroll_drag_offset)
                    / (list_h - thumb_h).max(1.0))
                .clamp(0.0, 1.0);
                self.list_scroll = ratio * max_scroll;
            }
        } else {
            self.list_dragging_scrollbar = false;
        }

        if in_list && !self.list_dragging_scrollbar && ctx.wheel_y.abs() > 0.001 {
            let step = if ctx.wheel_y.abs() > 4.0 {
                ctx.wheel_y * 0.85
            } else {
                ctx.wheel_y * 48.0
            };
            self.list_scroll = (self.list_scroll - step).clamp(0.0, max_scroll);
        } else {
            self.list_scroll = self.list_scroll.clamp(0.0, max_scroll);
        }

        let item_w = if max_scroll > 0.0 {
            list_w - sb_w - 3.0
        } else {
            list_w
        };
        let active_snapshot = self.active_path.clone();
        let scroll_val = self.list_scroll;
        let mut clicked_path: Option<PathBuf> = None;

        if filtered.is_empty() {
            ui.text(if self.entries.is_empty() {
                crate::stl!("no-replays-found")
            } else {
                crate::stl!("no-matching-replays")
            })
            .pos(ctx.ux(list_x + list_w * 0.5), ctx.uy(list_y + 44.0))
            .anchor(0.5, 0.5)
            .no_baseline()
            .size(ctx.tsz(11.5))
            .color(WinUiTheme::TEXT_TERTIARY)
            .draw();
        }

        ctx.with_scissor(ui, list_x, list_y, list_w, list_h, |ui| {
            for (idx, item) in filtered.iter().enumerate() {
                let ry = list_y + idx as f32 * row_step - scroll_val;
                if ry + row_h < list_y || ry > list_y + list_h {
                    continue;
                }
                let is_sel = active_snapshot.as_ref() == Some(&item.path);
                let row_hov = in_list
                    && !in_sb
                    && !self.list_dragging_scrollbar
                    && ctx.hovered(list_x, ry, item_w, row_h);

                let (bg, border) = if is_sel {
                    (WinUiTheme::CARD_BG_SELECTED, WinUiTheme::ACCENT_STROKE)
                } else if row_hov {
                    (WinUiTheme::CARD_BG_HOVER, WinUiTheme::STROKE_CTRL_TOP)
                } else {
                    (WinUiTheme::CARD_BG, WinUiTheme::STROKE_CARD)
                };
                fluent_card(ctx, ui, list_x, ry, item_w, row_h, 6.0, bg, border, false);

                // Official WinUI 3 NavigationView 3px × 20px vertically centered Accent Pill
                if is_sel {
                    let pill_h = 20.0;
                    fill_round(
                        ctx,
                        ui,
                        list_x + 2.0,
                        ry + (row_h - pill_h) * 0.5,
                        3.0,
                        pill_h,
                        1.5,
                        WinUiTheme::ACCENT,
                    );
                }

                let dot_col = if item.cache_hit || item.has_embedded_chart {
                    WinUiTheme::SUCCESS
                } else {
                    WinUiTheme::AMBER
                };
                ctx.circle(list_x + 14.0, ry + 15.5, 3.0, dot_col);

                let total_n = item.summary.perfect
                    + item.summary.good
                    + item.summary.bad
                    + item.summary.miss;
                let (badge_txt, badge_col) = if total_n == 0 {
                    ("--".to_string(), WinUiTheme::TEXT_TERTIARY)
                } else if item.summary.good == 0 && item.summary.bad == 0 && item.summary.miss == 0
                {
                    ("AP".to_string(), WinUiTheme::AMBER)
                } else if item.summary.bad == 0 && item.summary.miss == 0 {
                    ("FC".to_string(), WinUiTheme::ACCENT)
                } else {
                    let acc = ((item.summary.perfect as f64 + item.summary.good as f64 * 0.65)
                        / total_n as f64)
                        * 100.0;
                    (format!("{acc:.1}%"), WinUiTheme::TEXT_SECONDARY)
                };
                let badge_reserve = if badge_txt.len() <= 2 { 30.0 } else { 46.0 };

                ui.text(&item.chart_name)
                    .pos(ctx.ux(list_x + 22.0), ctx.uy(ry + 15.5))
                    .anchor(0.0, 0.5)
                    .no_baseline()
                    .max_width(ctx.us((item_w - 28.0 - badge_reserve).max(40.0)))
                    .size(ctx.tsz(11.8))
                    .color(WinUiTheme::TEXT_PRIMARY)
                    .draw_using(&BOLD_FONT);

                ui.text(&badge_txt)
                    .pos(ctx.ux(list_x + item_w - 10.0), ctx.uy(ry + 15.5))
                    .anchor(1.0, 0.5)
                    .no_baseline()
                    .size(ctx.tsz(10.0))
                    .color(badge_col)
                    .draw_using(&CODE_FONT);

                let lvl_prefix = if item.chart_level.trim().is_empty() {
                    String::new()
                } else {
                    format!("{} · ", item.chart_level.trim())
                };
                let stats_txt = format!(
                    "{lvl_prefix}P{} G{} B{} M{}",
                    item.summary.perfect,
                    item.summary.good,
                    item.summary.bad,
                    item.summary.miss,
                );
                ui.text(stats_txt)
                    .pos(ctx.ux(list_x + 12.0), ctx.uy(ry + 33.5))
                    .anchor(0.0, 0.5)
                    .no_baseline()
                    .max_width(ctx.us((item_w - 20.0).max(40.0)))
                    .size(ctx.tsz(9.8))
                    .color(WinUiTheme::TEXT_SECONDARY)
                    .draw_using(&CODE_FONT);

                let ts_str = format_recorded_at_short(&item.recorded_at, &item.path);
                ui.text(ts_str)
                    .pos(ctx.ux(list_x + 12.0), ctx.uy(ry + 48.5))
                    .anchor(0.0, 0.5)
                    .no_baseline()
                    .size(ctx.tsz(9.3))
                    .color(WinUiTheme::TEXT_TERTIARY)
                    .draw_using(&CODE_FONT);

                ui.text(format_time_ms(item.duration))
                    .pos(ctx.ux(list_x + item_w - 10.0), ctx.uy(ry + 48.5))
                    .anchor(1.0, 0.5)
                    .no_baseline()
                    .size(ctx.tsz(9.3))
                    .color(WinUiTheme::TEXT_TERTIARY)
                    .draw_using(&CODE_FONT);

                if row_hov && ctx.clicked {
                    clicked_path = Some(item.path.clone());
                }
            }
        });

        crate::winui::fluent_scroll_fades(
            ctx,
            ui,
            list_x,
            list_y,
            item_w,
            list_h,
            self.list_scroll,
            max_scroll,
            24.0,
            WinUiTheme::LAYER_DEFAULT,
        );

        fluent_scrollbar(
            ctx,
            ui,
            sb_x,
            list_y,
            list_h,
            self.list_scroll,
            max_scroll,
            content_h,
            self.list_dragging_scrollbar || in_sb,
        );

        if let Some(p) = clicked_path {
            self.focus = FocusField::None;
            self.open_rephi(p);
        }
    }

}
