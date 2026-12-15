use super::*;
use crate::file_preview::archive::Tree;
use std::sync::Arc;

fn tree_mut(app: &mut WaGpuiApp) -> Option<&mut Tree> {
    match &mut app.file_preview.as_mut()?.content {
        FilePreviewContent::Archive(tree) => Some(tree),
        _ => None,
    }
}

fn save(app: &mut WaGpuiApp, cx: &mut Context<WaGpuiApp>) {
    let Some(tree) = tree_mut(app) else { return };
    let Some(entry) = tree.selected.and_then(|i| tree.entries.get(i)).cloned() else {
        return;
    };
    if tree.busy {
        return;
    }
    let Some(path) = rfd::FileDialog::new()
        .set_file_name(entry.name())
        .save_file()
    else {
        return;
    };
    tree.busy = true;
    tree.status = "Extracting…".into();
    let bytes = tree.input();
    let input = bytes.clone();
    cx.spawn(async move |weak, cx| {
        let result = cx
            .background_executor()
            .spawn(async move { entry.extract(&input, &path) })
            .await;
        let _ = weak.update(cx, |app, cx| {
            if let Some(tree) = tree_mut(app)
                && Arc::ptr_eq(&tree.input(), &bytes)
            {
                tree.busy = false;
                tree.status = match result {
                    Ok(_) => "File saved".into(),
                    Err(e) => format!("Extraction failed: {e}"),
                };
                cx.notify();
            }
        });
    })
    .detach();
    cx.notify();
}

pub(super) fn render(
    tree: &Tree,
    query: &str,
    width: f32,
    pal: Palette,
    cx: &mut Context<WaGpuiApp>,
) -> AnyElement {
    let mut toolbar = div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap(px(10.))
        .bg(pal.bg_chrome)
        .p(px(12.))
        .child(
            div()
                .flex_1()
                .text_color(pal.text_secondary)
                .child(tree.status.clone()),
        );
    if !tree.busy
        && let Some(file) = tree.selected.and_then(|i| tree.entries.get(i))
    {
        toolbar = toolbar
            .child(
                div()
                    .truncate()
                    .max_w(px(width / 3.))
                    .child(file.name().to_owned()),
            )
            .child(primary_btn(
                "archive-extract",
                "Extract selected",
                pal,
                cx.listener(|app, _, _, cx| save(app, cx)),
            ));
    }
    let mut list = div()
        .id("archive-tree")
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .p(px(12.))
        .overflow_y_scroll();
    for (i, entry) in tree.entries.iter().enumerate() {
        if query.is_empty() {
            if entry
                .path
                .match_indices('/')
                .any(|(j, _)| tree.collapsed.contains(&entry.path[..j]))
            {
                continue;
            }
        } else if !entry.path.to_lowercase().contains(query) {
            continue;
        }
        let folder = entry.is_folder();
        let label = if folder {
            format!(
                "{}  {}",
                if tree.collapsed.contains(&entry.path) {
                    "▸"
                } else {
                    "▾"
                },
                entry.name()
            )
        } else if !query.is_empty() {
            entry.path.clone()
        } else {
            entry.name().to_string()
        };
        list = list.child(
            div()
                .id(("archive-entry", i))
                .flex()
                .items_center()
                .flex_shrink_0()
                .cursor_pointer()
                .rounded(px(6.))
                .pl(px(
                    12. + entry.path.matches('/').count().min(12) as f32 * 16.
                ))
                .pr(px(12.))
                .py(px(7.))
                .gap(px(12.))
                .when(tree.selected == Some(i), |d| d.bg(pal.bg_selected))
                .hover(move |s| s.bg(pal.bg_hover))
                .child(
                    div()
                        .flex_1()
                        .truncate()
                        .when(folder, |d| {
                            d.text_color(pal.accent)
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                        })
                        .child(label),
                )
                .when(!folder, |d| {
                    d.child(
                        div()
                            .text_color(pal.text_muted)
                            .child(crate::types::format_file_size(entry.size)),
                    )
                })
                .on_click(cx.listener(move |app, _, _, cx| {
                    if let Some(tree) = tree_mut(app)
                        && let Some(entry) = tree.entries.get(i)
                    {
                        if folder {
                            if !tree.collapsed.remove(&entry.path) {
                                tree.collapsed.insert(entry.path.clone());
                            }
                        } else {
                            tree.selected = Some(i);
                        }
                        cx.notify();
                    }
                })),
        );
    }
    div()
        .flex()
        .flex_col()
        .w(px(width.min(900.)))
        .h_full()
        .bg(pal.bg_list)
        .text_color(pal.text_primary)
        .text_size(px(13.))
        .child(toolbar)
        .child(list)
        .into_any_element()
}
