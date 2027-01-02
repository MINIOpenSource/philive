use super::super::*;
#[allow(unused_imports)]
use crate::winui::*;

impl RephiPlayerScene {
    pub(super) fn draw_event_viewer_winui(
        &mut self,
        ui: &mut Ui,
        ctx: &StudioCtx,
        ix: f32,
        mut y: f32,
        iw: f32,
        avail_h: f32,
    ) {
        let end_y = y + avail_h;

        let cur_flt = match self.event_filter {
            EventFilter::All => 0,
            EventFilter::Errors => 1,
            EventFilter::Judges => 2,
            EventFilter::Touches => 3,
        };
        if let Some(idx) = fluent_segmented(
            ctx,
            ui,
            ix,
            y,
            iw,
            26.0,
            &[crate::stl!("all"), crate::stl!("miss"), crate::stl!("judge"), crate::stl!("touch")],
            cur_flt,
            9.8,
        ) {
            self.event_filter = match idx {
                1 => EventFilter::Errors,
                2 => EventFilter::Judges,
                3 => EventFilter::Touches,
                _ => EventFilter::All,
            };
            if !self.event_follow {
                self.event_scroll = 0.0;
            }
        }
        y += 32.0;

        let filtered_indices: Vec<usize> = self
            .debug_events
            .iter()
            .enumerate()
            .filter(|(_, ev)| match self.event_filter {
                EventFilter::All => true,
                EventFilter::Errors => matches!(
                    ev.kind,
                    DebugEventKind::Judged { kind, .. } if kind >= 1
                ),
                EventFilter::Judges => matches!(
                    ev.kind,
                    DebugEventKind::HoldStart { .. } | DebugEventKind::Judged { .. }
                ),
                EventFilter::Touches => matches!(
                    ev.kind,
                    DebugEventKind::TouchDown { .. } | DebugEventKind::TouchUp { .. }
                ),
            })
            .map(|(idx, _)| idx)
            .collect();

        let follow_w = 58.0;
        fluent_section_header(
            ctx,
            ui,
            ix,
            y + 9.0,
            iw - follow_w - 6.0,
            crate::stl!("events"),
            &format!("{}", filtered_indices.len()),
        );
        if fluent_button_r(
            ctx,
            ui,
            ix + iw - follow_w,
            y,
            follow_w,
            20.0,
            10.0,
            if self.event_follow { crate::stl!("force-on") } else { crate::stl!("force-off") },
            if self.event_follow {
                WinBtnStyle::Toggled
            } else {
                WinBtnStyle::Standard
            },
            true,
            9.4,
            false,
        ) {
            self.event_follow = !self.event_follow;
        }
        y += 25.0;

        let list_h = (end_y - y).max(40.0);
        let row_h = 26.0;
        let row_step = 28.0;
        let content_h = filtered_indices.len() as f32 * row_step;
        let max_scroll = (content_h - list_h).max(0.0);

        let cur_pos = filtered_indices
            .partition_point(|&ei| self.debug_events[ei].time <= self.play_time + 1e-4);

        let sb_w = 8.0;
        let sb_x = ix + iw - sb_w;
        let in_list = ctx.hovered(ix, y, iw, list_h);
        let in_sb = max_scroll > 0.0 && ctx.hovered(sb_x - 3.0, y, sb_w + 6.0, list_h);

        if max_scroll > 0.0 {
            let thumb_h = ((list_h / content_h) * list_h).clamp(24.0, list_h);
            if in_sb && ctx.clicked {
                self.event_follow = false;
                self.event_dragging_scrollbar = true;
            }
            if !ctx.down {
                self.event_dragging_scrollbar = false;
            }
            if self.event_dragging_scrollbar {
                let ratio = ((ctx.my - y - thumb_h * 0.5) / (list_h - thumb_h).max(1.0))
                    .clamp(0.0, 1.0);
                self.event_scroll = ratio * max_scroll;
            }
        } else {
            self.event_dragging_scrollbar = false;
        }

        if in_list && !self.event_dragging_scrollbar && ctx.wheel_y.abs() > 0.001 {
            self.event_follow = false;
            let step = if ctx.wheel_y.abs() > 4.0 {
                ctx.wheel_y * 0.85
            } else {
                ctx.wheel_y * 42.0
            };
            self.event_scroll = (self.event_scroll - step).clamp(0.0, max_scroll);
        } else if self.event_follow && !self.event_dragging_scrollbar && !filtered_indices.is_empty()
        {
            let target_y = (cur_pos.saturating_sub(1) as f32 * row_step) - list_h * 0.42;
            self.event_scroll = target_y.clamp(0.0, max_scroll);
        } else {
            self.event_scroll = self.event_scroll.clamp(0.0, max_scroll);
        }

        let item_w = if max_scroll > 0.0 {
            iw - sb_w - 3.0
        } else {
            iw
        };
        let scroll_val = self.event_scroll;
        let mut clicked_seek: Option<(f64, Option<usize>)> = None;

        fluent_card(
            ctx,
            ui,
            ix,
            y,
            item_w,
            list_h,
            6.0,
            WinUiTheme::WELL_BG,
            WinUiTheme::STROKE_SURFACE,
            false,
        );

        if filtered_indices.is_empty() {
            ui.text(crate::stl!("no-events"))
                .pos(ctx.ux(ix + item_w * 0.5), ctx.uy(y + 36.0))
                .anchor(0.5, 0.5)
                .no_baseline()
                .size(ctx.tsz(11.0))
                .color(WinUiTheme::TEXT_TERTIARY)
                .draw();
        } else {
            let first_vis = ((scroll_val / row_step).floor() as usize).min(filtered_indices.len());
            let vis_count = ((list_h / row_step).ceil() as usize + 2)
                .min(filtered_indices.len() - first_vis);

            ctx.with_scissor(ui, ix + 1.0, y + 1.0, item_w - 2.0, list_h - 2.0, |ui| {
                for local_i in first_vis..(first_vis + vis_count) {
                    let ei = filtered_indices[local_i];
                    let ev = &self.debug_events[ei];
                    let ry = y + 3.0 + local_i as f32 * row_step - scroll_val;
                    if ry + row_h < y || ry > y + list_h {
                        continue;
                    }
                    let is_past = ev.time <= self.play_time + 1e-4;
                    let is_current = cur_pos > 0 && local_i == cur_pos - 1;
                    let is_sel_note = ev.note_item_idx.is_some()
                        && ev.note_item_idx == self.selected_item_idx;
                    let row_hov = in_list
                        && !in_sb
                        && !self.event_dragging_scrollbar
                        && ctx.hovered(ix + 3.0, ry, item_w - 6.0, row_h);

                    let bg = if is_sel_note {
                        WinUiTheme::CARD_BG_SELECTED
                    } else if is_current {
                        Color::new(0.376, 0.804, 1.0, 0.10)
                    } else if row_hov {
                        WinUiTheme::SUBTLE_HOVER
                    } else if is_past {
                        Color::new(1.0, 1.0, 1.0, 0.032)
                    } else {
                        Color::new(1.0, 1.0, 1.0, 0.015)
                    };
                    fill_round(ctx, ui, ix + 3.0, ry, item_w - 6.0, row_h, 4.0, bg);

                    let (tag, tag_col, detail, detail_col) = match ev.kind {
                        DebugEventKind::HoldStart {
                            line_id,
                            note_id,
                            perfect,
                            diff_ms,
                        } => (
                            if perfect { "HS·P" } else { "HS·G" }.to_string(),
                            if perfect { COL_LANE_HOLD } else { WinUiTheme::AMBER },
                            format!("L{line_id}·N{note_id} {diff_ms:+.1}ms"),
                            WinUiTheme::TEXT_PRIMARY,
                        ),
                        DebugEventKind::Judged {
                            line_id,
                            note_id,
                            lane,
                            kind,
                            diff_ms,
                            is_hold_break,
                        } => {
                            let lch = match lane {
                                1 => "H",
                                2 => "D",
                                3 => "F",
                                _ => "T",
                            };
                            let kch = match kind {
                                0 => "P",
                                1 => "G",
                                2 => "B",
                                _ => "M",
                            };
                            let suffix = if is_hold_break {
                                " 断连".to_string()
                            } else if let Some(ms) = diff_ms {
                                format!(" {ms:+.1}ms")
                            } else {
                                String::new()
                            };
                            (
                                format!("{lch}·{kch}"),
                                NoteTrackItem::kind_color(kind),
                                format!("L{line_id}·N{note_id}{suffix}"),
                                if kind >= 2 {
                                    NoteTrackItem::kind_color(kind)
                                } else {
                                    WinUiTheme::TEXT_PRIMARY
                                },
                            )
                        }
                        DebugEventKind::TouchDown { finger_count, pos } => (
                            format!("DN·{finger_count}"),
                            WinUiTheme::SUCCESS,
                            format!("({:+.2},{:+.2})", pos.0, pos.1),
                            WinUiTheme::TEXT_SECONDARY,
                        ),
                        DebugEventKind::TouchUp { finger_count, pos } => (
                            format!("UP·{finger_count}"),
                            WinUiTheme::AMBER,
                            format!("({:+.2},{:+.2})", pos.0, pos.1),
                            WinUiTheme::TEXT_TERTIARY,
                        ),
                    };

                    fill_round(
                        ctx,
                        ui,
                        ix + 4.5,
                        ry + 4.0,
                        2.5,
                        row_h - 8.0,
                        1.25,
                        if is_past {
                            tag_col
                        } else {
                            Color::new(tag_col.r, tag_col.g, tag_col.b, 0.45)
                        },
                    );

                    ui.text(format_time_ms(ev.time))
                        .pos(ctx.ux(ix + 11.0), ctx.uy(ry + row_h * 0.5))
                        .anchor(0.0, 0.5)
                        .no_baseline()
                        .size(ctx.tsz(9.1))
                        .color(if is_current {
                            WHITE
                        } else {
                            WinUiTheme::TEXT_TERTIARY
                        })
                        .draw_using(&CODE_FONT);

                    ui.text(&tag)
                        .pos(ctx.ux(ix + 76.0), ctx.uy(ry + row_h * 0.5))
                        .anchor(0.0, 0.5)
                        .no_baseline()
                        .size(ctx.tsz(9.3))
                        .color(tag_col)
                        .draw_using(&CODE_FONT);

                    ui.text(&detail)
                        .pos(ctx.ux(ix + item_w - 8.0), ctx.uy(ry + row_h * 0.5))
                        .anchor(1.0, 0.5)
                        .no_baseline()
                        .max_width(ctx.us((item_w - 122.0).max(40.0)))
                        .size(ctx.tsz(9.3))
                        .color(detail_col)
                        .draw_using(&CODE_FONT);

                    if row_hov && ctx.clicked {
                        clicked_seek = Some((ev.time, ev.note_item_idx));
                    }
                }

                let head_y = y + 2.0 + cur_pos as f32 * row_step - scroll_val;
                if head_y >= y && head_y <= y + list_h {
                    fill_round(
                        ctx,
                        ui,
                        ix + 4.0,
                        head_y - 1.0,
                        item_w - 8.0,
                        2.0,
                        1.0,
                        WinUiTheme::ACCENT,
                    );
                }
            });
        }

        crate::winui::fluent_scroll_fades(
            ctx,
            ui,
            ix + 1.0,
            y + 1.0,
            item_w - 2.0,
            list_h - 2.0,
            self.event_scroll,
            max_scroll,
            22.0,
            WinUiTheme::MICA_ALT,
        );

        fluent_scrollbar(
            ctx,
            ui,
            sb_x,
            y,
            list_h,
            self.event_scroll,
            max_scroll,
            content_h,
            self.event_dragging_scrollbar || in_sb,
        );

        if let Some((target_t, item_idx)) = clicked_seek {
            self.focus = FocusField::None;
            if let Some(idx) = item_idx {
                self.selected_item_idx = Some(idx);
            }
            self.set_playing(false);
            self.seek_to(target_t);
        }
    }

}
