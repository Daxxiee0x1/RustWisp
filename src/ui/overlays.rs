use crate::accounts::AccountRegistry;
use crate::emoji_sprites;
use crate::formatting;
use crate::image_editor::{self, EditTool};
use crate::store::sqlite::{ChatRow, MessageRow};
use crate::types::{
    format_file_size, AccountKind, ActiveCallState, BlurStrength, BusinessLabel, EmojiCategory,
    EmojiSkinTone, IncomingCallOffer, MediaKind, MessageDirection, MessageId, MuteDuration,
    PinDurationChoice, PrivacyBlurConfig, PrivacyBlurField, ScheduledMessage, StatusUpdateItem,
    VoipVideoSourceMode,
};
use crate::ui::app::{
    CachedGif, InlineModal, LightboxMedia, LocalSticker, PendingAttachment, PickerMode,
    RightDrawerMode, SidebarTab, StickerPreview, UiMsg,
};
use crate::ui::icons;
use crate::ui::palette::Palette;
use crate::video_engine::InlineVideoPlayer;
use iced::mouse;
use iced::widget::{
    button, column, container, horizontal_space, image, mouse_area, row, scrollable, slider,
    stack, text, text_input, vertical_space,
};
use iced::{Alignment, Background, Border, Color, ContentFit, Element, Length, Shadow, Vector};

/// Captures mouse/touch/wheel events over full-screen overlays so the underlying chat never
/// scrolls or receives clicks, WITHOUT calling `renderer.with_layer(...)` (which triggers an
/// `iced 0.13` `wgpu` SVG/image z-order & post-close ghosting bug in `iced::widget::opaque`).
struct BlockPointer<'a, Message> {
    content: Element<'a, Message>,
}

fn block_pointer<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    Element::new(BlockPointer {
        content: content.into(),
    })
}

impl<'a, Message> iced::advanced::Widget<Message, iced::Theme, iced::Renderer>
    for BlockPointer<'a, Message>
{
    fn size(&self) -> iced::Size<Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> iced::Size<Length> {
        self.content.as_widget().size_hint()
    }

    fn tag(&self) -> iced::advanced::widget::tree::Tag {
        self.content.as_widget().tag()
    }

    fn state(&self) -> iced::advanced::widget::tree::State {
        self.content.as_widget().state()
    }

    fn children(&self) -> Vec<iced::advanced::widget::Tree> {
        self.content.as_widget().children()
    }

    fn diff(&self, tree: &mut iced::advanced::widget::Tree) {
        self.content.as_widget().diff(tree);
    }

    fn layout(
        &self,
        tree: &mut iced::advanced::widget::Tree,
        renderer: &iced::Renderer,
        limits: &iced::advanced::layout::Limits,
    ) -> iced::advanced::layout::Node {
        self.content.as_widget().layout(tree, renderer, limits)
    }

    fn operate(
        &self,
        state: &mut iced::advanced::widget::Tree,
        layout: iced::advanced::Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn iced::advanced::widget::Operation,
    ) {
        self.content
            .as_widget()
            .operate(state, layout, renderer, operation);
    }

    fn on_event(
        &mut self,
        state: &mut iced::advanced::widget::Tree,
        event: iced::Event,
        layout: iced::advanced::Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn iced::advanced::Clipboard,
        shell: &mut iced::advanced::Shell<'_, Message>,
        viewport: &iced::Rectangle,
    ) -> iced::event::Status {
        let is_pointer = matches!(event, iced::Event::Mouse(_) | iced::Event::Touch(_));
        let status = self.content.as_widget_mut().on_event(
            state, event, layout, cursor, renderer, clipboard, shell, viewport,
        );
        if status == iced::event::Status::Captured {
            status
        } else if is_pointer && cursor.is_over(layout.bounds()) {
            iced::event::Status::Captured
        } else {
            iced::event::Status::Ignored
        }
    }

    fn mouse_interaction(
        &self,
        state: &iced::advanced::widget::Tree,
        layout: iced::advanced::Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &iced::Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        self.content
            .as_widget()
            .mouse_interaction(state, layout, cursor, viewport, renderer)
    }

    fn draw(
        &self,
        tree: &iced::advanced::widget::Tree,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        style: &iced::advanced::renderer::Style,
        layout: iced::advanced::Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &iced::Rectangle,
    ) {
        self.content
            .as_widget()
            .draw(tree, renderer, theme, style, layout, cursor, viewport);
    }

    fn overlay<'b>(
        &'b mut self,
        state: &'b mut iced::advanced::widget::Tree,
        layout: iced::advanced::Layout<'_>,
        renderer: &iced::Renderer,
        translation: Vector,
    ) -> Option<iced::advanced::overlay::Element<'b, Message, iced::Theme, iced::Renderer>> {
        self.content
            .as_widget_mut()
            .overlay(state, layout, renderer, translation)
    }
}

/// Transparent click-outside backdrop that closes any floating popover without shifting layout.
pub fn backdrop_layer<'a>(scrim: Color, dismiss: UiMsg) -> Element<'a, UiMsg> {
    mouse_area(
        container(text(""))
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |_| container::Style {
                background: Some(Background::Color(scrim)),
                ..Default::default()
            }),
    )
    .on_press(dismiss)
    .into()
}

pub fn view_chat_list_menu_overlay<'a>(
    pal: Palette,
    account_kind: &AccountKind,
    anim: f32,
) -> Element<'a, UiMsg> {
    let eased = ease_out_cubic(anim);
    let target_h = if account_kind.is_business() { 384.0 } else { 226.0 };
    let slide_top = 54.0 - (1.0 - eased) * 10.0;
    let mut m = column![].spacing(2).padding(8);
    if account_kind.is_business() {
        m = m
            .push(menu_item(pal, icons::STOREFRONT, "Business tools", UiMsg::SelectTab(SidebarTab::BusinessTools), pal.text_primary))
            .push(menu_item(pal, icons::ADVERTISE, "Advertise", UiMsg::SelectTab(SidebarTab::Advertise), pal.text_primary))
            .push(menu_item(pal, icons::BROADCAST, "Business broadcast", UiMsg::SelectTab(SidebarTab::Broadcast), pal.text_primary))
            .push(menu_item(pal, icons::CATALOGUE, "Catalogue", UiMsg::SelectTab(SidebarTab::BusinessTools), pal.text_primary))
            .push(menu_item(pal, icons::QUICK_REPLY, "Quick replies", UiMsg::SelectTab(SidebarTab::BusinessTools), pal.text_primary))
            .push(divider(pal));
    }
    m = m
        .push(menu_item(pal, icons::COMMUNITIES, "New group", UiMsg::OpenInlineModal(InlineModal::NewGroup), pal.text_primary))
        .push(menu_item(pal, icons::STAR, "Starred messages", UiMsg::SelectTab(SidebarTab::Starred), pal.text_primary))
        .push(menu_item(pal, icons::CHECK_ALL, "Mark all as read", UiMsg::MarkAllRead, pal.text_primary))
        .push(divider(pal))
        .push(menu_item(pal, icons::LOCK, "Lock app", UiMsg::LockNow, pal.text_primary))
        .push(menu_item(pal, icons::LOGOUT, "Log out", UiMsg::Logout, pal.danger));

    let card = floating_card(pal, m, 236.0, target_h);
    container(
        column![
            row![horizontal_space().width(Length::Fixed(180.0)), card],
            vertical_space(),
        ]
        .padding([slide_top.max(40.0) as u16, 0]),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

pub fn view_header_menu_overlay<'a>(
    pal: Palette,
    chat: Option<&ChatRow>,
    anim: f32,
) -> Element<'a, UiMsg> {
    let eased = ease_out_cubic(anim);
    let is_group = chat.is_some_and(|c| c.jid.as_str().ends_with("@g.us"));
    let is_muted = chat.is_some_and(|c| c.muted_until > 0);
    let is_pinned = chat.is_some_and(|c| c.pinned);
    let is_archived = chat.is_some_and(|c| c.archived);
    let jid = chat.map(|c| c.jid.clone());

    let mut m = column![
        menu_item(
            pal,
            icons::CONTACT,
            if is_group { "Group info" } else { "Contact info" },
            UiMsg::SetRightDrawer(RightDrawerMode::ContactInfo),
            pal.text_primary,
        ),
        menu_item(
            pal,
            icons::PHOTO,
            "Media, links & docs",
            UiMsg::SetRightDrawer(RightDrawerMode::MediaGallery),
            pal.text_primary,
        ),
        menu_item(
            pal,
            icons::SEARCH,
            "Search in chat",
            UiMsg::SetRightDrawer(RightDrawerMode::InChatSearch),
            pal.text_primary,
        ),
    ]
    .spacing(2)
    .padding(8);

    if let Some(j) = jid {
        m = m
            .push(menu_item(
                pal,
                icons::PIN,
                if is_pinned { "Unpin chat" } else { "Pin chat" },
                UiMsg::TogglePinChat(j.clone()),
                pal.text_primary,
            ))
            .push(menu_item(
                pal,
                if is_muted { icons::BELL } else { icons::MUTE },
                if is_muted { "Unmute notifications" } else { "Mute notifications (8h)" },
                UiMsg::SetChatMuteDuration(
                    j.clone(),
                    if is_muted { MuteDuration::Unmute } else { MuteDuration::Hours8 },
                ),
                pal.text_primary,
            ))
            .push(menu_item(
                pal,
                icons::CHATS,
                if chat.is_some_and(|c| c.unread > 0) {
                    "Mark as read"
                } else {
                    "Mark as unread"
                },
                UiMsg::ToggleChatUnread(j.clone()),
                pal.text_primary,
            ))
            .push(menu_item(
                pal,
                icons::ARCHIVE,
                if is_archived { "Unarchive chat" } else { "Archive chat" },
                UiMsg::ToggleArchiveChat(j),
                pal.text_primary,
            ));
    }

    m = m
        .push(menu_item(
            pal,
            icons::CHECK_ALL,
            "Select messages",
            UiMsg::ToggleMultiSelectMode,
            pal.text_primary,
        ))
        .push(menu_item(
            pal,
            icons::DOCUMENT,
            "Export chat (.txt)",
            UiMsg::ExportActiveChat,
            pal.text_primary,
        ))
        .push(menu_item(pal, icons::CLOSE, "Close chat", UiMsg::CloseChat, pal.text_primary))
        .push(divider(pal))
        .push(menu_item(pal, icons::TRASH, "Clear chat", UiMsg::ClearCurrentChat, pal.danger))
        .push(menu_item(pal, icons::LOGOUT, "Delete chat", UiMsg::DeleteCurrentChat, pal.danger));

    let slide_top = 54.0 - (1.0 - eased) * 10.0;
    let card = floating_card(pal, m, 236.0, 412.0);
    container(
        column![
            row![horizontal_space(), card].padding([slide_top.max(40.0) as u16, 18]),
            vertical_space(),
        ],
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

pub fn view_attach_menu_overlay<'a>(
    pal: Palette,
    account_kind: &AccountKind,
    anim: f32,
) -> Element<'a, UiMsg> {
    let eased = ease_out_cubic(anim);
    let target_h = if account_kind.is_business() { 386.0 } else { 306.0 };
    let mut items = column![
        attach_row(pal, icons::DOCUMENT, Color::from_rgb(0.498, 0.400, 1.0), "Document", UiMsg::AttachDocument),
        attach_row(pal, icons::PHOTO, Color::from_rgb(0.0, 0.482, 0.988), "Photos & videos", UiMsg::AttachPhoto),
        attach_row(pal, icons::AUDIO, Color::from_rgb(0.976, 0.451, 0.086), "Audio / Voice note", UiMsg::AttachAudio),
        attach_row(pal, icons::CONTACT, Color::from_rgb(0.0, 0.616, 0.886), "Contact card (vCard)", UiMsg::OpenInlineModal(InlineModal::Contact)),
        attach_row(pal, icons::POLL, Color::from_rgb(1.0, 0.737, 0.220), "Native Poll", UiMsg::OpenInlineModal(InlineModal::Poll)),
        attach_row(pal, icons::EVENT, Color::from_rgb(0.925, 0.282, 0.600), "Calendar Event", UiMsg::OpenInlineModal(InlineModal::Event)),
        attach_row(pal, icons::LOCATION, Color::from_rgb(0.145, 0.765, 0.455), "Location pin", UiMsg::OpenInlineModal(InlineModal::Location)),
        attach_row(pal, icons::PLUS_CIRCLE, pal.accent, "New WebP sticker", UiMsg::CreateSticker),
    ]
    .spacing(2)
    .padding(8);

    if account_kind.is_business() {
        items = items
            .push(divider(pal))
            .push(attach_row(pal, icons::CATALOGUE, Color::from_rgb(0.376, 0.647, 0.980), "Catalogue", UiMsg::SelectTab(SidebarTab::BusinessTools)))
            .push(attach_row(pal, icons::QUICK_REPLY, Color::from_rgb(0.980, 0.800, 0.082), "Quick replies", UiMsg::SelectTab(SidebarTab::BusinessTools)));
    }

    let slide_bottom = (1.0 - eased) * 12.0;
    let card = floating_card(pal, items, 236.0, target_h);
    container(
        column![
            vertical_space(),
            row![card, horizontal_space()].padding([0, 8]),
            vertical_space().height(Length::Fixed((12.0 - slide_bottom).max(0.0))),
        ]
        .padding([0, 0]),
    )
    .padding([0, 0])
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

#[allow(clippy::too_many_arguments)]
pub fn view_picker_overlay<'a>(
    pal: Palette,
    mode: PickerMode,
    search: &'a str,
    emoji_category: EmojiCategory,
    emoji_skin_tone: EmojiSkinTone,
    recent_emojis: &'a [String],
    reacting_to_msg: Option<&'a MessageId>,
    gifs_loading: bool,
    tenor_enabled: bool,
    gif_results: &'a [CachedGif],
    gif_error: Option<&'a str>,
    local_stickers: &'a [LocalSticker],
    sticker_pack_draft: &'a str,
    anim: f32,
) -> Element<'a, UiMsg> {
    let eased = ease_out_cubic(anim);
    let body: Element<'a, UiMsg> = match mode {
        PickerMode::Emoji => {
            let q = search.trim().to_lowercase();
            let tone = emoji_skin_tone.to_crate();
            let matched: Vec<String> = if !q.is_empty() {
                emojis::iter()
                    .filter(|e| {
                        e.name().to_lowercase().contains(&q)
                            || e.shortcodes().any(|s| s.to_lowercase().contains(&q))
                    })
                    .map(|e| {
                        e.with_skin_tone(tone)
                            .unwrap_or(e)
                            .as_str()
                            .to_string()
                    })
                    .filter(|s| emoji_sprites::has_sprite(s))
                    .take(120)
                    .collect()
            } else if emoji_category == EmojiCategory::Recents {
                recent_emojis
                    .iter()
                    .filter(|s| emoji_sprites::has_sprite(s))
                    .take(120)
                    .cloned()
                    .collect()
            } else if let Some(grp) = emoji_category.group() {
                grp.emojis()
                    .map(|e| {
                        e.with_skin_tone(tone)
                            .unwrap_or(e)
                            .as_str()
                            .to_string()
                    })
                    .filter(|s| emoji_sprites::has_sprite(s))
                    .take(120)
                    .collect()
            } else {
                Vec::new()
            };
            emoji_sprites::warm_batch(matched.iter().map(String::as_str));

            let cat_row = scrollable(
                row(EmojiCategory::ALL.into_iter().map(|cat| {
                    let active = cat == emoji_category && q.is_empty();
                    button(
                        text(cat.label())
                            .size(11)
                            .color(if active { pal.accent } else { pal.text_muted }),
                    )
                    .padding([4, 8])
                    .style(move |_t, s| button::Style {
                        background: Some(Background::Color(if active {
                            pal.accent_dim
                        } else if matches!(s, button::Status::Hovered) {
                            pal.bg_hover
                        } else {
                            Color::TRANSPARENT
                        })),
                        text_color: if active { pal.accent } else { pal.text_muted },
                        border: Border {
                            radius: 8.0.into(),
                            ..Default::default()
                        },
                        ..Default::default()
                    })
                    .on_press(UiMsg::SelectEmojiCategory(cat))
                    .into()
                }))
                .spacing(4),
            )
            .direction(scrollable::Direction::Horizontal(
                scrollable::Scrollbar::new().width(3).scroller_width(3),
            ));

            let tone_row = row(EmojiSkinTone::ALL.into_iter().map(|st| {
                let (r, g, b) = st.swatch_rgb();
                let active = st == emoji_skin_tone;
                button(text(" ").size(8))
                    .width(Length::Fixed(16.0))
                    .height(Length::Fixed(16.0))
                    .style(move |_t, _s| button::Style {
                        background: Some(Background::Color(Color::from_rgb(r, g, b))),
                        border: Border {
                            color: if active { pal.text_primary } else { Color::TRANSPARENT },
                            width: if active { 2.0 } else { 0.0 },
                            radius: 8.0.into(),
                        },
                        ..Default::default()
                    })
                    .on_press(UiMsg::SelectEmojiSkinTone(st))
                    .into()
            }))
            .spacing(5)
            .align_y(Alignment::Center);

            let mut grid = column![].spacing(4).padding([4, 4]);
            if matched.is_empty() {
                grid = grid.push(
                    text("No emojis matched your search.")
                        .size(12)
                        .color(pal.text_muted),
                );
            } else {
                for chunk in matched.chunks(10) {
                    let row_el = row(chunk.iter().map(|e| {
                        let em_owned = e.clone();
                        let msg = if let Some(mid) = reacting_to_msg {
                            UiMsg::ReactToMessage(mid.clone(), em_owned)
                        } else {
                            UiMsg::InsertEmoji(em_owned)
                        };
                        button(emoji_sprites::render_emoji_cached(e, 24.0))
                            .padding([5, 6])
                            .style(move |_t, s| ghost_btn(pal, s))
                            .on_press(msg)
                            .into()
                    }))
                    .spacing(3);
                    grid = grid.push(row_el);
                }
            }
            column![
                row![cat_row].width(Length::Fill),
                row![
                    text(if reacting_to_msg.is_some() {
                        "Pick a reaction"
                    } else if q.is_empty() {
                        emoji_category.label()
                    } else {
                        "Search results"
                    })
                    .size(11)
                    .color(pal.text_muted),
                    horizontal_space(),
                    text("Tone").size(10).color(pal.text_muted),
                    tone_row,
                ]
                .align_y(Alignment::Center)
                .spacing(8),
                scrollable(grid).height(Length::Fill),
            ]
            .spacing(6)
            .height(Length::Fill)
            .into()
        }
        PickerMode::Gif => {
            let local_bar = row![
                button(
                    row![
                        icons::icon(icons::PLUS_CIRCLE, 14.0, pal.on_accent),
                        text("Pick local GIF / MP4").size(12).color(pal.on_accent),
                    ]
                    .align_y(Alignment::Center)
                    .spacing(6),
                )
                .padding([6, 12])
                .style(move |_t, s| primary_btn(pal, s))
                .on_press(UiMsg::PickLocalGif),
                horizontal_space(),
                button(text("Search").size(12).color(pal.accent))
                    .padding([6, 12])
                    .style(move |_t, s| ghost_btn(pal, s))
                    .on_press(UiMsg::SearchGifs),
            ]
            .align_y(Alignment::Center)
            .spacing(8);

            let content: Element<'a, UiMsg> = if !tenor_enabled {
                container(
                    text("Remote GIF search is off in Settings > General (zero third-party mode). You can still send local GIF/MP4 files above.")
                        .size(12)
                        .color(pal.text_muted),
                )
                .center_x(Length::Fill)
                .center_y(Length::Fill)
                .height(Length::Fill)
                .padding(12)
                .into()
            } else if gifs_loading {
                container(text("Searching GIFs...").size(13).color(pal.text_muted))
                    .center_x(Length::Fill)
                    .center_y(Length::Fill)
                    .height(Length::Fill)
                    .into()
            } else if let Some(err) = gif_error {
                container(
                    column![
                        text(err).size(12).color(pal.text_muted),
                        button(text("Open Settings > General").size(12).color(pal.accent))
                            .padding([5, 10])
                            .style(move |_t, s| ghost_btn(pal, s))
                            .on_press(UiMsg::SelectTab(SidebarTab::Settings)),
                    ]
                    .align_x(Alignment::Center)
                    .spacing(8),
                )
                .center_x(Length::Fill)
                .center_y(Length::Fill)
                .height(Length::Fill)
                .padding(12)
                .into()
            } else if gif_results.is_empty() {
                container(
                    text("Type a keyword and press Enter (or click Search) to browse GIFs.")
                        .size(13)
                        .color(pal.text_muted),
                )
                .center_x(Length::Fill)
                .center_y(Length::Fill)
                .height(Length::Fill)
                .into()
            } else {
                let mut grid = column![].spacing(8).padding(6);
                let indexed: Vec<(usize, &CachedGif)> = gif_results.iter().enumerate().collect();
                for chunk in indexed.chunks(3) {
                    let row_el = row(chunk.iter().map(|(idx, g)| {
                        button(
                            image(g.handle.clone())
                                .width(Length::Fixed(128.0))
                                .height(Length::Fixed(80.0)),
                        )
                        .padding(2)
                        .style(move |_t, s| ghost_btn(pal, s))
                        .on_press(UiMsg::SendGifItem(*idx))
                        .into()
                    }))
                    .spacing(8);
                    grid = grid.push(row_el);
                }
                scrollable(grid).height(Length::Fill).into()
            };
            column![local_bar, content]
                .spacing(8)
                .height(Length::Fill)
                .into()
        }
        PickerMode::Stickers => {
            let pack_bar = row![
                text_input("Official WhatsApp Sticker Pack ID...", sticker_pack_draft)
                    .on_input(UiMsg::StickerPackDraftChanged)
                    .on_submit(UiMsg::FetchStickerPack)
                    .padding(6)
                    .size(11)
                    .style(move |_t, s| input_style(pal, s)),
                button(text("Load pack").size(11).color(pal.on_accent))
                    .padding([6, 10])
                    .style(move |_t, s| primary_btn(pal, s))
                    .on_press(UiMsg::FetchStickerPack),
            ]
            .align_y(Alignment::Center)
            .spacing(6);

            let create_tile: Element<'a, UiMsg> = button(
                column![
                    icons::icon(icons::PLUS_CIRCLE, 22.0, pal.accent),
                    text("Create").size(12).color(pal.text_primary),
                ]
                .align_x(Alignment::Center)
                .spacing(6),
            )
            .width(Length::Fixed(84.0))
            .height(Length::Fixed(84.0))
            .padding(10)
            .style(move |_t, s| ghost_btn(pal, s))
            .on_press(UiMsg::CreateSticker)
            .into();

            let mut tiles: Vec<Element<'a, UiMsg>> = vec![create_tile];
            for (idx, st) in local_stickers.iter().enumerate() {
                let tile_btn = button(
                    image(st.handle.clone())
                        .width(Length::Fixed(76.0))
                        .height(Length::Fixed(76.0)),
                )
                .padding(4)
                .style(move |_t, s| ghost_btn(pal, s))
                .on_press(UiMsg::SendSavedSticker(idx));
                tiles.push(
                    mouse_area(tile_btn)
                        .on_right_press(UiMsg::RemoveSavedSticker(idx))
                        .into(),
                );
            }
            let mut grid = column![
                pack_bar,
                text(format!(
                    "Favorite stickers ({}) · Right-click to remove",
                    local_stickers.len()
                ))
                .size(11)
                .color(pal.text_muted),
            ]
            .spacing(8)
            .padding(6);
            let mut iter = tiles.into_iter();
            loop {
                let chunk: Vec<Element<'a, UiMsg>> = iter.by_ref().take(4).collect();
                if chunk.is_empty() {
                    break;
                }
                grid = grid.push(row(chunk).spacing(8));
            }
            scrollable(grid).height(Length::Fill).into()
        }
    };

    let tabs = row![
        picker_tab(pal, "Emoji", PickerMode::Emoji, mode),
        picker_tab(pal, "GIF", PickerMode::Gif, mode),
        picker_tab(pal, "Stickers", PickerMode::Stickers, mode),
    ]
    .spacing(6);

    let inner = column![
        text_input("Search emojis, GIFs, or stickers", search)
            .on_input(UiMsg::PickerSearchChanged)
            .on_submit(UiMsg::SearchGifs)
            .padding(8)
            .style(move |_t, s| input_style(pal, s)),
        body,
        container(tabs).center_x(Length::Fill).padding([2, 0]),
    ]
    .spacing(8)
    .padding(12);

    let slide_bottom = (1.0 - eased) * 12.0;
    let card = floating_card(pal, inner, 456.0, 376.0);
    container(
        column![
            vertical_space(),
            row![card, horizontal_space()].padding([0, 8]),
            vertical_space().height(Length::Fixed((12.0 - slide_bottom).max(0.0))),
        ],
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

/// Floating WhatsApp message reaction bar + context action sheet.
pub fn view_message_actions_overlay<'a>(
    pal: Palette,
    msg: &'a MessageRow,
    sticker_is_fav: bool,
    is_business: bool,
    labels: &'a [BusinessLabel],
    anchor_x: f32,
    anchor_y: f32,
    win_w: f32,
    win_h: f32,
) -> Element<'a, UiMsg> {
    let is_out = matches!(msg.direction, MessageDirection::Outgoing);
    let quick_emojis = ["👍", "❤️", "😂", "😮", "😢", "🙏"];
    emoji_sprites::warm_batch(quick_emojis);
    let mut rx_row = row(quick_emojis.into_iter().map(|em| {
        let id = msg.id.clone();
        button(emoji_sprites::render_emoji(em, 22.0))
            .padding([5, 7])
            .style(move |_t, s| ghost_btn(pal, s))
            .on_press(UiMsg::ReactToMessage(id, em.to_string()))
            .into()
    }))
    .spacing(4)
    .align_y(Alignment::Center);
    rx_row = rx_row.push(
        button(icons::icon(icons::PLUS_CIRCLE, 18.0, pal.text_muted))
            .padding([5, 7])
            .style(move |_t, s| ghost_btn(pal, s))
            .on_press(UiMsg::OpenReactionEmojiPicker(msg.id.clone())),
    );
    let rx_bar = container(rx_row)
    .padding([6, 10])
    .style(move |_| container::Style {
        background: Some(Background::Color(pal.bg_popover)),
        border: Border {
            color: pal.border_subtle,
            width: 1.0,
            radius: 22.0.into(),
        },
        shadow: Shadow {
            color: Color::from_rgba(0.0, 0.0, 0.0, 0.35),
            offset: Vector::new(0.0, 6.0),
            blur_radius: 18.0,
        },
        ..Default::default()
    });

    let mut actions = column![
        menu_item(pal, icons::REPLY, "Reply", UiMsg::BeginReply(msg.id.clone()), pal.text_primary),
        menu_item(pal, icons::FORWARD, "Forward", UiMsg::OpenForwardModal(msg.id.clone()), pal.text_primary),
        menu_item(pal, icons::COPY, "Copy text", UiMsg::CopyMessageText(msg.body.clone()), pal.text_primary),
        menu_item(pal, icons::EDIT, "Select part of text", UiMsg::BeginBubbleTextSelect(msg.id.clone(), msg.body.clone()), pal.text_primary),
        menu_item(
            pal,
            icons::STAR,
            if msg.starred { "Unstar message" } else { "Star message" },
            UiMsg::ToggleStarMessage(msg.id.clone()),
            pal.text_primary,
        ),
        row![
            icons::icon(icons::PIN, 14.0, pal.text_muted),
            text("Pin:").size(12).color(pal.text_primary),
            row(PinDurationChoice::ALL.into_iter().map(|d| {
                let mid = msg.id.clone();
                button(text(d.label()).size(11).color(pal.accent))
                    .padding([3, 7])
                    .style(move |_t, s| ghost_btn(pal, s))
                    .on_press(UiMsg::PinSpecificMessageWithDuration(mid, d))
                    .into()
            }))
            .spacing(4),
        ]
        .align_y(Alignment::Center)
        .spacing(6)
        .padding([4, 10]),
        menu_item(pal, icons::CHECK_ALL, "Select messages", UiMsg::BeginSelectWith(msg.id.clone()), pal.text_primary),
        menu_item(pal, icons::INFO, "Message info", UiMsg::InspectMessage(msg.id.clone()), pal.text_primary),
    ]
    .spacing(2)
    .padding(8);
    if is_business && !labels.is_empty() {
        let mut lbl_row = row![text("Tag:").size(11).color(pal.text_muted)].spacing(4).align_y(Alignment::Center);
        for lbl in labels.iter().take(4) {
            let attached = msg.rich.label_ids.iter().any(|id| id == &lbl.id);
            lbl_row = lbl_row.push(
                button(text(&lbl.name).size(10).color(if attached { pal.on_accent } else { pal.text_primary }))
                    .padding([2, 6])
                    .style(move |_t, s| if attached { primary_btn(pal, s) } else { ghost_btn(pal, s) })
                    .on_press(UiMsg::ToggleMessageLabel(
                        msg.chat_jid.as_str().to_string(),
                        msg.id.as_str().to_string(),
                        lbl.id.clone(),
                        !attached,
                    )),
            );
        }
        actions = actions.push(container(lbl_row).padding([3, 10]));
    }
    if msg.chat_jid.as_str().ends_with("@g.us") {
        actions = actions.push(menu_item(
            pal,
            icons::SHIELD_ALERT,
            "Report to group admins",
            UiMsg::ReportMessageToGroupAdmins(msg.chat_jid.as_str().to_string(), msg.id.as_str().to_string()),
            pal.danger,
        ));
    }

    if let Some(att) = &msg.media {
        if att.kind == MediaKind::Sticker {
            if let Some(sp) = att.local_path.clone().or_else(|| att.thumb_path.clone()) {
                actions = actions.push(menu_item(
                    pal,
                    icons::STAR,
                    if sticker_is_fav {
                        "Remove from Favorites"
                    } else {
                        "Add to Favorites"
                    },
                    UiMsg::ToggleFavoriteStickerByPath(sp),
                    if sticker_is_fav { pal.danger } else { pal.accent },
                ));
            }
        }
    }

    if !msg.rich.view_once {
        if let Some(att) = &msg.media {
        if let Some(lp) = &att.local_path {
            let fname = att
                .file_name
                .clone()
                .unwrap_or_else(|| format!("whatsapp_{}.bin", att.kind.as_str()));
            actions = actions.push(menu_item(
                pal,
                icons::DOWNLOAD,
                "Save to file...",
                UiMsg::SaveMediaAs(lp.clone(), fname),
                pal.accent,
            ));
        } else {
            actions = actions.push(menu_item(
                pal,
                icons::DOWNLOAD,
                "Download media",
                UiMsg::RequestDownloadMedia(msg.id.clone()),
                pal.accent,
            ));
        }
        }
    }

    if is_out && !msg.deleted && msg.media.is_none() {
        actions = actions.push(menu_item(
            pal,
            icons::EDIT,
            "Edit message",
            UiMsg::BeginEditMessage(msg.id.clone()),
            pal.text_primary,
        ));
    }

    actions = actions
        .push(divider(pal))
        .push(menu_item(
            pal,
            icons::PIN,
            "Pin for 24 hours",
            UiMsg::PinMessageWithDuration(msg.id.clone(), PinDurationChoice::Hours24),
            pal.text_primary,
        ))
        .push(menu_item(
            pal,
            icons::PIN,
            "Pin for 30 days",
            UiMsg::PinMessageWithDuration(msg.id.clone(), PinDurationChoice::Days30),
            pal.text_primary,
        ))
        .push(menu_item(
            pal,
            icons::BOOKMARK,
            if msg.rich.kept { "Unkeep message" } else { "Keep message" },
            UiMsg::KeepMessageToggle(msg.id.clone(), !msg.rich.kept),
            pal.text_primary,
        ))
        .push(menu_item(
            pal,
            icons::SHIELD_ALERT,
            "Report spam",
            UiMsg::ReportMessageSpam(msg.id.clone()),
            pal.danger,
        ))
        .push(divider(pal))
        .push(menu_item(
            pal,
            icons::TRASH,
            "Delete for me",
            UiMsg::DeleteMessageForMe(msg.id.clone()),
            pal.danger,
        ));

    if is_out && !msg.deleted {
        actions = actions.push(menu_item(
            pal,
            icons::TRASH,
            "Delete for everyone",
            UiMsg::RevokeMessageForEveryone(msg.id.clone()),
            pal.danger,
        ));
    }

    let menu_card = container(actions)
        .width(Length::Fixed(236.0))
        .style(move |_| popover_box(pal));

    let clamped_x = anchor_x.min((win_w - 280.0).max(16.0)).max(16.0);
    let clamped_y = anchor_y.min((win_h - 440.0).max(16.0)).max(16.0);

    container(
        column![rx_bar, menu_card]
            .align_x(Alignment::Start)
            .spacing(8),
    )
    .padding(iced::Padding {
        top: clamped_y,
        right: 0.0,
        bottom: 0.0,
        left: clamped_x,
    })
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

#[allow(clippy::too_many_arguments)]
pub fn view_modal_overlay<'a>(
    pal: Palette,
    modal: InlineModal,
    chats: &'a [ChatRow],
    poll_q: &'a str,
    poll_opts: &'a [String],
    poll_multi: bool,
    ev_title: &'a str,
    ev_desc: &'a str,
    ev_loc: &'a str,
    ev_time: &'a str,
    contact_name: &'a str,
    contact_phone: &'a str,
    loc_name: &'a str,
    loc_addr: &'a str,
    loc_lat: &'a str,
    loc_lng: &'a str,
    group_subject: &'a str,
    group_phones: &'a str,
    schedule_mins: &'a str,
    schedule_preview: String,
    scheduled_for_chat: Vec<ScheduledMessage>,
) -> Element<'a, UiMsg> {
    let dialog_body: Element<'a, UiMsg> = match modal {
        InlineModal::None => column![].into(),
        InlineModal::Poll => {
            let mut opts_col = column![].spacing(8);
            for (idx, opt) in poll_opts.iter().enumerate() {
                opts_col = opts_col.push(
                    text_input(&format!("Option {}", idx + 1), opt)
                        .on_input(move |v| UiMsg::PollOptionChanged(idx, v))
                        .padding(8)
                        .style(move |_t, s| input_style(pal, s)),
                );
            }
            column![
                text("Create Native WhatsApp Poll").size(16).color(pal.text_primary),
                text_input("Ask a question", poll_q)
                    .on_input(UiMsg::PollQuestionChanged)
                    .padding(9)
                    .style(move |_t, s| input_style(pal, s)),
                opts_col,
                row![
                    button(text("+ Add option").size(12).color(pal.accent))
                        .padding([6, 10])
                        .style(move |_t, s| ghost_btn(pal, s))
                        .on_press(UiMsg::AddPollOption),
                    horizontal_space(),
                    button(
                        text(if poll_multi {
                            "Multiple answers: ON"
                        } else {
                            "Multiple answers: OFF"
                        })
                        .size(12)
                        .color(if poll_multi { pal.accent } else { pal.text_muted }),
                    )
                    .padding([6, 10])
                    .style(move |_t, s| ghost_btn(pal, s))
                    .on_press(UiMsg::TogglePollMulti),
                ]
                .align_y(Alignment::Center),
                modal_footer(pal, "Send Poll", UiMsg::SubmitPoll),
            ]
            .spacing(10)
            .into()
        }
        InlineModal::Event => column![
            text("Create Calendar Event").size(16).color(pal.text_primary),
            text_input("Event name", ev_title)
                .on_input(UiMsg::EventTitleChanged)
                .padding(9)
                .style(move |_t, s| input_style(pal, s)),
            text_input("Description (optional)", ev_desc)
                .on_input(UiMsg::EventDescChanged)
                .padding(8)
                .style(move |_t, s| input_style(pal, s)),
            row![
                text_input("Location (optional)", ev_loc)
                    .on_input(UiMsg::EventLocChanged)
                    .padding(8)
                    .style(move |_t, s| input_style(pal, s)),
                text_input("Hours from now (e.g. 2)", ev_time)
                    .on_input(UiMsg::EventTimeChanged)
                    .padding(8)
                    .style(move |_t, s| input_style(pal, s)),
            ]
            .spacing(8),
            modal_footer(pal, "Send Event", UiMsg::SubmitEvent),
        ]
        .spacing(10)
        .into(),
        InlineModal::Contact => {
            let mut quick = row![].spacing(6);
            for c in chats.iter().filter(|c| !c.jid.as_str().ends_with("@g.us")).take(4) {
                let n = c.name.clone();
                let p = c.jid.as_str().split('@').next().unwrap_or("").to_string();
                quick = quick.push(
                    button(text(c.name.clone()).size(11).color(pal.text_primary))
                        .padding([5, 9])
                        .style(move |_t, s| ghost_btn(pal, s))
                        .on_press(UiMsg::PickContactQuick(n, p)),
                );
            }
            column![
                text("Share Contact Card (vCard 3.0)").size(16).color(pal.text_primary),
                quick,
                text_input("Contact full name", contact_name)
                    .on_input(UiMsg::ContactNameChanged)
                    .padding(8)
                    .style(move |_t, s| input_style(pal, s)),
                text_input("Phone with country code (e.g. +62812...)", contact_phone)
                    .on_input(UiMsg::ContactPhoneChanged)
                    .on_submit(UiMsg::SubmitContactCard)
                    .padding(8)
                    .style(move |_t, s| input_style(pal, s)),
                modal_footer(pal, "Send Contact", UiMsg::SubmitContactCard),
            ]
            .spacing(10)
            .into()
        }
        InlineModal::Location => column![
            text("Send Location Pin").size(16).color(pal.text_primary),
            text_input("Place name (optional)", loc_name)
                .on_input(UiMsg::LocNameChanged)
                .padding(8)
                .style(move |_t, s| input_style(pal, s)),
            text_input("Address (optional)", loc_addr)
                .on_input(UiMsg::LocAddrChanged)
                .padding(8)
                .style(move |_t, s| input_style(pal, s)),
            row![
                text_input("Latitude (e.g. -6.2088)", loc_lat)
                    .on_input(UiMsg::LocLatChanged)
                    .padding(8)
                    .style(move |_t, s| input_style(pal, s)),
                text_input("Longitude (e.g. 106.8456)", loc_lng)
                    .on_input(UiMsg::LocLngChanged)
                    .padding(8)
                    .style(move |_t, s| input_style(pal, s)),
            ]
            .spacing(8),
            modal_footer(pal, "Send Location", UiMsg::SubmitLocation),
        ]
        .spacing(10)
        .into(),
        InlineModal::NewGroup => column![
            text("Create New WhatsApp Group").size(16).color(pal.text_primary),
            text_input("Group subject", group_subject)
                .on_input(UiMsg::NewGroupSubjectChanged)
                .padding(9)
                .style(move |_t, s| input_style(pal, s)),
            text_input("Member phone numbers (comma-separated, e.g. 62812..., 62813...)", group_phones)
                .on_input(UiMsg::NewGroupPhonesChanged)
                .on_submit(UiMsg::SubmitNewGroup)
                .padding(9)
                .style(move |_t, s| input_style(pal, s)),
            modal_footer(pal, "Create Group", UiMsg::SubmitNewGroup),
        ]
        .spacing(10)
        .into(),
        InlineModal::Forward => {
            let mut list = column![].spacing(4);
            for c in chats.iter().take(24) {
                let target = c.jid.clone();
                let title = if c.name.contains('@') || c.name.trim().is_empty() {
                    formatting::format_jid_human(c.jid.as_str())
                } else {
                    c.name.clone()
                };
                list = list.push(
                    button(
                        row![
                            text(title)
                                .size(13)
                                .shaping(text::Shaping::Advanced)
                                .color(pal.text_primary),
                            horizontal_space(),
                            text("Forward").size(11).color(pal.accent),
                        ]
                        .align_y(Alignment::Center),
                    )
                    .width(Length::Fill)
                    .padding([8, 10])
                    .style(move |_t, s| ghost_btn(pal, s))
                    .on_press(UiMsg::ConfirmForwardToChat(target)),
                );
            }
            column![
                row![
                    text("Forward message to...").size(16).color(pal.text_primary),
                    horizontal_space(),
                    button(icons::icon(icons::CLOSE, 16.0, pal.text_muted))
                        .padding(6)
                        .style(move |_t, s| ghost_btn(pal, s))
                        .on_press(UiMsg::OpenInlineModal(InlineModal::None)),
                ]
                .align_y(Alignment::Center),
                scrollable(list).height(Length::Fixed(280.0)),
            ]
            .spacing(10)
            .into()
        }
        InlineModal::Schedule => {
            let preset_row = row([("5 min", "5"), ("15 min", "15"), ("30 min", "30"), ("1 hour", "60"), ("3 hours", "180")].into_iter().map(|(lbl, val)| {
                let active = schedule_mins.trim() == val;
                button(text(lbl).size(11).color(if active { pal.on_accent } else { pal.text_primary }))
                    .padding([5, 10])
                    .style(move |_t, s| button::Style {
                        background: Some(Background::Color(if active {
                            pal.accent
                        } else if matches!(s, button::Status::Hovered) {
                            pal.bg_hover
                        } else {
                            pal.bg_chrome
                        })),
                        text_color: if active { pal.on_accent } else { pal.text_primary },
                        border: Border {
                            color: if active { pal.accent } else { pal.border_subtle },
                            width: 1.0,
                            radius: 10.0.into(),
                        },
                        ..Default::default()
                    })
                    .on_press(UiMsg::ScheduleMinsChanged(val.to_string()))
                    .into()
            }))
            .spacing(6);

            let mut col = column![
                row![
                    icons::icon(icons::CLOCK, 18.0, pal.accent),
                    text("Schedule message").size(16).color(pal.text_primary),
                ]
                .align_y(Alignment::Center)
                .spacing(8),
                text("Message will send automatically while RustWisp is running and connected.")
                    .size(12)
                    .color(pal.text_muted),
                container(
                    text(if schedule_preview.trim().is_empty() {
                        "Type a message in the chat composer first to schedule it.".to_string()
                    } else {
                        schedule_preview
                    })
                    .size(13)
                    .shaping(text::Shaping::Advanced)
                    .color(pal.text_primary),
                )
                .width(Length::Fill)
                .padding(10)
                .style(move |_| container::Style {
                    background: Some(Background::Color(pal.bg_card_inner)),
                    border: Border {
                        color: pal.border_subtle,
                        width: 1.0,
                        radius: 8.0.into(),
                    },
                    ..Default::default()
                }),
                preset_row,
                text_input("Delay in minutes (e.g. 30)", schedule_mins)
                    .on_input(UiMsg::ScheduleMinsChanged)
                    .on_submit(UiMsg::SubmitScheduledMessage)
                    .padding(9)
                    .style(move |_t, s| input_style(pal, s)),
                modal_footer(pal, "Schedule send", UiMsg::SubmitScheduledMessage),
            ]
            .spacing(10);

            if !scheduled_for_chat.is_empty() {
                let mut qlist = column![text(format!("Queued ({})", scheduled_for_chat.len())).size(12).color(pal.accent)].spacing(6);
                for item in scheduled_for_chat {
                    let sid = item.id;
                    let when = format!(
                        "{} {}",
                        formatting::format_date_divider(item.send_at),
                        formatting::format_local_time(item.send_at)
                    );
                    qlist = qlist.push(
                        row![
                            column![
                                text(item.body)
                                    .size(12)
                                    .shaping(text::Shaping::Advanced)
                                    .color(pal.text_primary),
                                text(when).size(11).color(pal.text_muted),
                            ]
                            .spacing(2)
                            .width(Length::Fill),
                            button(text("Cancel").size(11).color(pal.danger))
                                .padding([4, 8])
                                .style(move |_t, s| ghost_btn(pal, s))
                                .on_press(UiMsg::CancelScheduledMessage(sid)),
                        ]
                        .align_y(Alignment::Center)
                        .spacing(8),
                    );
                }
                col = col.push(divider(pal)).push(scrollable(qlist).height(Length::Fixed(120.0)));
            }
            col.into()
        }
    };

    container(
        container(dialog_body)
            .width(Length::Fixed(460.0))
            .padding(20)
            .style(move |_| popover_box(pal)),
    )
    .center_x(Length::Fill)
    .center_y(Length::Fill)
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

/// Full WhatsApp Web Lightbox overlay: sender avatar & timestamp, zoom controls, action toolbar,
/// live full-screen video player + transport controls, floating circular prev/next arrows,
/// and clickable bottom photo+video thumbnail filmstrip.
pub fn view_lightbox_overlay<'a>(
    pal: Palette,
    lb: &'a LightboxMedia,
    sender_avatar: Element<'static, UiMsg>,
    gallery_thumbs: Vec<(usize, Option<image::Handle>, bool, Option<String>)>,
    active_video: Option<&'a crate::video_engine::InlineVideoPlayer>,
    has_prev: bool,
    has_next: bool,
    anim: f32,
) -> Element<'a, UiMsg> {
    let eased = ease_out_cubic(anim.clamp(0.05, 1.0));
    let zoom_pad = ((1.0 - eased) * 28.0) as u16;
    let sub = if lb.time_label.is_empty() {
        lb.meta_line.clone()
    } else if lb.meta_line.is_empty() {
        lb.time_label.clone()
    } else {
        format!("{} · {}", lb.time_label, lb.meta_line)
    };

    let mut actions = row![
        sender_avatar,
        column![
            text(&lb.sender_name)
                .size(14)
                .font(iced::Font {
                    weight: iced::font::Weight::Medium,
                    ..iced::Font::DEFAULT
                })
                .shaping(text::Shaping::Advanced)
                .color(pal.text_primary),
            text(sub).size(11).color(pal.text_muted),
        ]
        .spacing(2),
        horizontal_space(),
    ]
    .align_y(Alignment::Center)
    .spacing(6);

    if !lb.is_video {
        actions = actions
            .push(
                button(icons::icon(icons::ZOOM_OUT, 15.0, pal.text_primary))
                    .padding([4, 10])
                    .style(move |_t, s| ghost_btn(pal, s))
                    .on_press(UiMsg::ZoomLightbox(-25)),
            )
            .push(
                button(text(format!("{}%", lb.zoom_pct)).size(11).color(pal.text_muted))
                    .padding([5, 8])
                    .style(move |_t, s| ghost_btn(pal, s))
                    .on_press(UiMsg::ZoomLightbox(0)),
            )
            .push(
                button(icons::icon(icons::ZOOM_IN, 15.0, pal.text_primary))
                    .padding([4, 10])
                    .style(move |_t, s| ghost_btn(pal, s))
                    .on_press(UiMsg::ZoomLightbox(25)),
            );
    } else {
        actions = actions.push(
            button(text("PiP").size(11).color(pal.accent))
                .padding([5, 10])
                .style(move |_t, s| ghost_btn(pal, s))
                .on_press(UiMsg::ToggleVideoPip),
        );
    }

    if let Some(mid) = &lb.message_id {
        actions = actions
            .push(
                button(icons::icon(icons::REPLY, 16.0, pal.text_primary))
                    .padding(8)
                    .style(move |_t, s| ghost_btn(pal, s))
                    .on_press(UiMsg::LightboxReply(mid.clone())),
            )
            .push(
                button(icons::icon(
                    icons::STAR,
                    16.0,
                    if lb.starred { pal.accent } else { pal.text_primary },
                ))
                .padding(8)
                .style(move |_t, s| ghost_btn(pal, s))
                .on_press(UiMsg::ToggleStarMessage(mid.clone())),
            )
            .push(
                button(icons::icon(icons::FORWARD, 16.0, pal.text_primary))
                    .padding(8)
                    .style(move |_t, s| ghost_btn(pal, s))
                    .on_press(UiMsg::LightboxForward(mid.clone())),
            );
    }

    if let Some(path) = &lb.open_path {
        actions = actions.push(
            button(icons::icon(icons::DOWNLOAD, 16.0, pal.text_primary))
                .padding(8)
                .style(move |_t, s| ghost_btn(pal, s))
                .on_press(UiMsg::SaveMediaAs(path.clone(), lb.file_name.clone())),
        );
        actions = actions.push(
            button(icons::icon(icons::EXTERNAL_OPEN, 16.0, pal.text_primary))
                .padding(8)
                .style(move |_t, s| ghost_btn(pal, s))
                .on_press(UiMsg::OpenMediaFile(path.clone())),
        );
    }
    if lb.is_view_once {
        actions = actions.push(
            container(text("1 · View once (closes permanently)").size(11).color(pal.on_accent))
                .padding([5, 10])
                .style(move |_| container::Style {
                    background: Some(Background::Color(pal.accent)),
                    border: Border { radius: 10.0.into(), ..Default::default() },
                    ..Default::default()
                }),
        );
    }
    actions = actions.push(
        button(icons::icon(icons::CLOSE, 18.0, pal.text_primary))
            .padding(8)
            .style(move |_t, s| ghost_btn(pal, s))
            .on_press(UiMsg::CloseLightbox),
    );

    let nav_circle = move |svg_b: &'static [u8], msg: UiMsg| {
        button(
            container(icons::icon(svg_b, 20.0, pal.text_primary))
                .center_x(Length::Fixed(38.0))
                .center_y(Length::Fixed(38.0)),
        )
        .padding(0)
        .style(move |_t, s| button::Style {
            background: Some(Background::Color(if matches!(s, button::Status::Hovered) {
                pal.bg_hover
            } else {
                Color::from_rgba(0.25, 0.27, 0.29, 0.72)
            })),
            text_color: pal.text_primary,
            border: Border {
                radius: 19.0.into(),
                ..Default::default()
            },
            ..Default::default()
        })
        .on_press(msg)
    };

    let center_media_view: Element<'a, UiMsg> = if lb.is_video {
        let vpath = lb
            .video_path
            .clone()
            .or_else(|| lb.open_path.clone())
            .unwrap_or_else(|| lb.source_path.clone());
        let vmid = lb
            .message_id
            .clone()
            .unwrap_or_else(|| MessageId::new(format!("lb-{}", lb.file_name)));
        let is_playing = active_video.is_some_and(|v| v.playing);
        let frame_handle = active_video
            .and_then(|v| v.current_handle().cloned())
            .unwrap_or_else(|| lb.handle.clone());
        let pos_s = active_video.map(|v| v.position_secs()).unwrap_or(0);
        let dur_s = active_video.map(|v| v.duration_secs()).unwrap_or(0);
        let prog = active_video.map(|v| v.progress()).unwrap_or(0.0);
        let muted = active_video.is_some_and(|v| v.muted);
        let vol = active_video.map(|v| v.volume_pct).unwrap_or(100);

        let video_img = image(frame_handle)
            .content_fit(ContentFit::Contain)
            .width(Length::Fill)
            .height(Length::Fill);
        let clickable_video: Element<'a, UiMsg> = if let Some(err_msg) = &lb.video_error {
            container(
                column![
                    icons::icon(icons::VIDEO, 36.0, pal.text_muted),
                    text("Inline video playback unavailable")
                        .size(15)
                        .color(pal.text_primary),
                    text(err_msg.as_str()).size(12).color(pal.text_muted),
                    button(
                        row![
                            icons::icon(icons::EXTERNAL_OPEN, 14.0, pal.on_accent),
                            text("Open in System Player").size(12).color(pal.on_accent),
                        ]
                        .align_y(Alignment::Center)
                        .spacing(6),
                    )
                    .padding([8, 16])
                    .style(move |_t, s| primary_btn(pal, s))
                    .on_press(UiMsg::OpenMediaFile(vpath.clone())),
                ]
                .align_x(Alignment::Center)
                .spacing(10),
            )
            .center_x(Length::Fill)
            .center_y(Length::Fill)
            .into()
        } else if is_playing {
            button(video_img)
                .padding(0)
                .width(Length::Fill)
                .height(Length::Fill)
                .style(|_t, _s| button::Style::default())
                .on_press(UiMsg::TogglePlayVideo(vmid.clone(), vpath.clone()))
                .into()
        } else {
            let play_circle = container(icons::icon(icons::PLAY, 28.0, Color::WHITE))
                .center_x(Length::Fixed(64.0))
                .center_y(Length::Fixed(64.0))
                .style(|_| container::Style {
                    background: Some(Background::Color(Color::from_rgba(0.0, 0.0, 0.0, 0.62))),
                    border: Border {
                        color: Color::from_rgba(1.0, 1.0, 1.0, 0.30),
                        width: 1.5,
                        radius: 32.0.into(),
                    },
                    ..Default::default()
                });
            button(
                stack![
                    video_img,
                    container(play_circle)
                        .center_x(Length::Fill)
                        .center_y(Length::Fill),
                ]
                .width(Length::Fill)
                .height(Length::Fill),
            )
            .padding(0)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(|_t, _s| button::Style::default())
            .on_press(UiMsg::TogglePlayVideo(vmid.clone(), vpath.clone()))
            .into()
        };

        let transport = container(
            row![
                button(
                    row![
                        icons::icon(
                            if is_playing { icons::PAUSE } else { icons::PLAY },
                            14.0,
                            pal.on_accent
                        ),
                        text(if is_playing { "Pause" } else { "Play" })
                            .size(12)
                            .color(pal.on_accent),
                    ]
                    .align_y(Alignment::Center)
                    .spacing(5),
                )
                .padding([6, 12])
                .style(move |_t, s| primary_btn(pal, s))
                .on_press(UiMsg::TogglePlayVideo(vmid, vpath)),
                text(format!(
                    "{:02}:{:02} / {:02}:{:02}",
                    pos_s / 60,
                    pos_s % 60,
                    dur_s / 60,
                    dur_s % 60
                ))
                .size(12)
                .color(pal.text_muted),
                slider(0.0_f32..=1.0_f32, prog, UiMsg::SeekVideo)
                    .step(0.01_f32)
                    .width(Length::Fill),
                button(
                    text(if muted {
                        "Muted".to_string()
                    } else {
                        format!("Vol {vol}%")
                    })
                    .size(11)
                    .color(pal.text_primary),
                )
                .padding([5, 8])
                .style(move |_t, s| ghost_btn(pal, s))
                .on_press(UiMsg::ToggleVideoMute),
                slider(0u8..=100u8, if muted { 0 } else { vol }, UiMsg::SetVideoVolume)
                    .width(Length::Fixed(86.0)),
            ]
            .align_y(Alignment::Center)
            .spacing(10),
        )
        .max_width(780.0)
        .padding([8, 14])
        .style(move |_| container::Style {
            background: Some(Background::Color(Color::from_rgba(0.11, 0.12, 0.13, 0.92))),
            border: Border {
                color: pal.border_subtle,
                width: 1.0,
                radius: 12.0.into(),
            },
            ..Default::default()
        });

        column![
            container(clickable_video)
                .center_x(Length::Fill)
                .center_y(Length::Fill)
                .width(Length::Fill)
                .height(Length::Fill),
            container(transport).center_x(Length::Fill).padding([6, 0]),
        ]
        .spacing(8)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    } else if lb.zoom_pct > 100 {
        // Never place `Length::Fill` inside a `Direction::Both` scrollable in `iced 0.13`
        // (unbounded horizontal constraints collapse the child width and make the image vanish).
        let scale = f32::from(lb.zoom_pct) / 100.0;
        let (nat_w, nat_h) = if lb.img_w > 0 && lb.img_h > 0 {
            (lb.img_w as f32, lb.img_h as f32)
        } else {
            (900.0, 620.0)
        };
        let fit = (900.0 / nat_w).min(620.0 / nat_h).min(1.5);
        let disp_w = (nat_w * fit * scale).clamp(160.0, 4096.0);
        let disp_h = (nat_h * fit * scale).clamp(160.0, 4096.0);
        scrollable(
            container(
                image(lb.handle.clone())
                    .content_fit(ContentFit::Contain)
                    .width(Length::Fixed(disp_w))
                    .height(Length::Fixed(disp_h)),
            )
            .width(Length::Shrink)
            .height(Length::Shrink)
            .padding(24),
        )
        .direction(scrollable::Direction::Both {
            vertical: scrollable::Scrollbar::new().width(6).scroller_width(6),
            horizontal: scrollable::Scrollbar::new().width(6).scroller_width(6),
        })
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    } else if lb.zoom_pct < 100 {
        let scale = f32::from(lb.zoom_pct).max(25.0) / 100.0;
        let (nat_w, nat_h) = if lb.img_w > 0 && lb.img_h > 0 {
            (lb.img_w as f32, lb.img_h as f32)
        } else {
            (900.0, 620.0)
        };
        let fit = (900.0 / nat_w).min(620.0 / nat_h).min(1.2);
        let disp_w = (nat_w * fit * scale).max(120.0);
        let disp_h = (nat_h * fit * scale).max(120.0);
        container(
            image(lb.handle.clone())
                .content_fit(ContentFit::Contain)
                .width(Length::Fixed(disp_w))
                .height(Length::Fixed(disp_h)),
        )
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    } else {
        container(
            image(lb.handle.clone())
                .content_fit(ContentFit::Contain)
                .width(Length::Fill)
                .height(Length::Fill),
        )
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    };

    let mut stage = row![]
        .align_y(Alignment::Center)
        .spacing(12)
        .padding([12 + zoom_pad, 20 + zoom_pad]);
    if has_prev {
        stage = stage.push(nav_circle(icons::CHEVRON_LEFT, UiMsg::StepLightbox(-1)));
    }
    stage = stage.push(center_media_view);
    if has_next {
        stage = stage.push(nav_circle(icons::CHEVRON_RIGHT, UiMsg::StepLightbox(1)));
    }

    let mut main_col = column![
        container(actions)
            .width(Length::Fill)
            .padding([10, 18])
            .style(move |_| container::Style {
                background: Some(Background::Color(pal.bg_chrome)),
                border: Border {
                    color: pal.border_subtle,
                    width: 1.0,
                    ..Default::default()
                },
                ..Default::default()
            }),
        container(stage).width(Length::Fill).height(Length::Fill),
    ]
    .width(Length::Fill)
    .height(Length::Fill);

    if !gallery_thumbs.is_empty() {
        let strip_row = row(gallery_thumbs.into_iter().map(|(idx, maybe_h, is_cur, vid_badge)| {
            let base_thumb: Element<'a, UiMsg> = if let Some(h) = maybe_h {
                image(h)
                    .content_fit(ContentFit::Cover)
                    .width(Length::Fixed(56.0))
                    .height(Length::Fixed(56.0))
                    .into()
            } else {
                container(icons::icon(
                    if vid_badge.is_some() { icons::VIDEO } else { icons::PHOTO },
                    18.0,
                    pal.text_muted,
                ))
                    .center_x(Length::Fixed(56.0))
                    .center_y(Length::Fixed(56.0))
                    .into()
            };
            let inner: Element<'a, UiMsg> = if let Some(dur_lbl) = vid_badge {
                stack![
                    base_thumb,
                    container(
                        container(
                            row![
                                icons::icon(icons::VIDEO, 9.0, Color::WHITE),
                                text(dur_lbl).size(9).color(Color::WHITE),
                            ]
                            .align_y(Alignment::Center)
                            .spacing(2),
                        )
                        .padding([1, 4])
                        .style(|_| container::Style {
                            background: Some(Background::Color(Color::from_rgba(0.0, 0.0, 0.0, 0.72))),
                            border: Border { radius: 4.0.into(), ..Default::default() },
                            ..Default::default()
                        })
                    )
                    .align_x(Alignment::Start)
                    .align_y(Alignment::End)
                    .padding(2)
                    .width(Length::Fixed(56.0))
                    .height(Length::Fixed(56.0)),
                ]
                .width(Length::Fixed(56.0))
                .height(Length::Fixed(56.0))
                .into()
            } else {
                base_thumb
            };
            button(
                container(inner)
                    .width(Length::Fixed(56.0))
                    .height(Length::Fixed(56.0))
                    .clip(true)
                    .style(move |_| container::Style {
                        background: Some(Background::Color(pal.bg_card_inner)),
                        border: Border {
                            color: if is_cur { pal.accent } else { pal.border_subtle },
                            width: if is_cur { 3.0 } else { 1.0 },
                            radius: 6.0.into(),
                        },
                        ..Default::default()
                    }),
            )
            .padding(0)
            .style(|_t, _s| button::Style::default())
            .on_press(UiMsg::JumpLightboxIndex(idx))
            .into()
        }))
        .spacing(8)
        .align_y(Alignment::Center);

        main_col = main_col.push(
            container(
                scrollable(
                    container(strip_row)
                        .width(Length::Shrink)
                        .padding([10, 16]),
                )
                    .direction(scrollable::Direction::Horizontal(
                        scrollable::Scrollbar::new().width(4).scroller_width(4),
                    ))
                    .width(Length::Shrink),
            )
            .center_x(Length::Fill)
            .width(Length::Fill)
            .style(move |_| container::Style {
                background: Some(Background::Color(pal.bg_chrome)),
                border: Border {
                    color: pal.border_subtle,
                    width: 1.0,
                    ..Default::default()
                },
                ..Default::default()
            }),
        );
    }

    block_pointer(
        container(main_col)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |_| container::Style {
                background: Some(Background::Color(Color::from_rgba(
                    0.067,
                    0.075,
                    0.082,
                    0.98 * eased,
                ))),
                ..Default::default()
            }),
    )
}

/// WhatsApp Web/Desktop-style pure-Rust in-app Document & File Preview overlay
/// (PDF, DOCX/ODT, XLSX/ODS/CSV, PPTX/ODP, EPUB, ZIP/APK, JSON/Code/Text, Binary Inspector):
/// - Top bar: sender avatar, `Sender · filename.ext`, timestamp, `Edit` pill dropdown,
///   Search, Reply, Star, Forward, Download, External Open, and Close.
/// - Deep charcoal stage with crisp centered document page/sheet/slide.
/// - Floating bottom-right vertical page-counter + up/down + zoom +/- pill.
pub fn view_file_preview_overlay<'a>(
    pal: Palette,
    fp: &'a crate::file_preview::FilePreviewState,
    sender_avatar: Element<'static, UiMsg>,
    motion_phase: f32,
) -> Element<'a, UiMsg> {
    use crate::file_preview::{DocAlign, DocBlock, DocParagraph, FilePreviewContent};

    let size_lbl = crate::types::format_file_size(fp.file_size);
    let header_title = if fp.sender_name.is_empty() {
        fp.file_name.clone()
    } else {
        format!("{} · {}", fp.sender_name, fp.file_name)
    };
    let header_sub = if !fp.time_label.is_empty() {
        fp.time_label.clone()
    } else if let FilePreviewContent::RichDoc { subtitle, .. } = &fp.content {
        format!("{subtitle} · {size_lbl}")
    } else {
        format!("{} · {size_lbl}", fp.kind_badge)
    };

    let is_pdf = matches!(fp.content, FilePreviewContent::Pdf { .. });
    let edit_label = if is_pdf { "Edit PDF" } else { "Actions" };

    let mut top_bar = row![
        sender_avatar,
        column![
            text(header_title)
                .size(13)
                .font(iced::Font {
                    weight: iced::font::Weight::Medium,
                    ..iced::Font::DEFAULT
                })
                .shaping(text::Shaping::Advanced)
                .color(pal.text_primary),
            text(header_sub).size(11).color(pal.text_muted),
        ]
        .spacing(2),
        horizontal_space(),
        // Pill dropdown matching WhatsApp Desktop's "Edit PDF v" pill
        button(
            row![
                icons::icon(icons::EDIT, 14.0, pal.text_primary),
                text(edit_label).size(12).color(pal.text_primary),
                icons::icon(icons::CHEVRON_DOWN, 12.0, pal.text_muted),
            ]
            .align_y(Alignment::Center)
            .spacing(6),
        )
        .padding([6, 12])
        .style(move |_t, s| button::Style {
            background: Some(Background::Color(if fp.show_edit_menu || matches!(s, button::Status::Hovered) {
                pal.bg_hover
            } else {
                Color::from_rgba(1.0, 1.0, 1.0, 0.05)
            })),
            text_color: pal.text_primary,
            border: Border {
                color: pal.border_subtle,
                width: 1.0,
                radius: 16.0.into(),
            },
            ..Default::default()
        })
        .on_press(UiMsg::ToggleFilePreviewEditMenu),
        button(icons::icon(
            icons::SEARCH,
            16.0,
            if fp.search_open { pal.accent } else { pal.text_primary },
        ))
        .padding(8)
        .style(move |_t, s| ghost_btn(pal, s))
        .on_press(UiMsg::ToggleFilePreviewSearch),
    ]
    .align_y(Alignment::Center)
    .spacing(6);

    if let Some(mid) = &fp.message_id {
        top_bar = top_bar
            .push(
                button(icons::icon(icons::REPLY, 16.0, pal.text_primary))
                    .padding(8)
                    .style(move |_t, s| ghost_btn(pal, s))
                    .on_press(UiMsg::FilePreviewReply(mid.clone())),
            )
            .push(
                button(icons::icon(
                    icons::STAR,
                    16.0,
                    if fp.starred { pal.accent } else { pal.text_primary },
                ))
                .padding(8)
                .style(move |_t, s| ghost_btn(pal, s))
                .on_press(UiMsg::ToggleStarMessage(mid.clone())),
            )
            .push(
                button(icons::icon(icons::FORWARD, 16.0, pal.text_primary))
                    .padding(8)
                    .style(move |_t, s| ghost_btn(pal, s))
                    .on_press(UiMsg::FilePreviewForward(mid.clone())),
            );
    }

    top_bar = top_bar
        .push(
            button(
                row![
                    icons::icon(icons::EXTERNAL_OPEN, 14.0, pal.text_primary),
                    text("Open with...").size(12).color(pal.text_primary),
                ]
                .align_y(Alignment::Center)
                .spacing(6),
            )
            .padding([6, 11])
            .style(move |_t, s| ghost_btn(pal, s))
            .on_press(UiMsg::OpenMediaFile(fp.path.clone())),
        )
        .push(
            button(icons::icon(icons::DOWNLOAD, 16.0, pal.text_primary))
                .padding(8)
                .style(move |_t, s| ghost_btn(pal, s))
                .on_press(UiMsg::SaveMediaAs(fp.path.clone(), fp.file_name.clone())),
        )
        .push(
            button(icons::icon(icons::CLOSE, 18.0, pal.text_primary))
                .padding(8)
                .style(move |_t, s| ghost_btn(pal, s))
                .on_press(UiMsg::CloseFilePreview),
        );

    let q_lower = fp.search_query.trim().to_ascii_lowercase();
    let body: Element<'a, UiMsg> = match &fp.content {
        FilePreviewContent::Pdf {
            page_index,
            page_count,
            rendered,
            loading,
            error,
            ..
        } => {
            if *loading {
                // Animated white A4 paper loading skeleton while `hayro` rasterizes off-thread.
                let pulse = 0.78 + 0.08 * (motion_phase * 4.2).sin();
                let bar_col = Color::from_rgb(pulse, pulse + 0.02, pulse + 0.04);
                let sk_bar = move |w_px: f32, h_px: f32| -> Element<'a, UiMsg> {
                    container(text(""))
                        .width(Length::Fixed(w_px))
                        .height(Length::Fixed(h_px))
                        .style(move |_| container::Style {
                            background: Some(Background::Color(bar_col)),
                            border: Border { radius: 4.0.into(), ..Default::default() },
                            ..Default::default()
                        })
                        .into()
                };
                let sk_sheet = container(
                    column![
                        container(sk_bar(260.0, 20.0)).center_x(Length::Fill),
                        container(sk_bar(190.0, 14.0)).center_x(Length::Fill),
                        container(text(""))
                            .width(Length::Fill)
                            .height(Length::Fixed(1.5))
                            .style(|_| container::Style {
                                background: Some(Background::Color(Color::from_rgb(0.82, 0.84, 0.86))),
                                ..Default::default()
                            }),
                        sk_bar(480.0, 12.0),
                        sk_bar(540.0, 12.0),
                        sk_bar(510.0, 12.0),
                        sk_bar(420.0, 12.0),
                        container(
                            column![sk_bar(460.0, 11.0), sk_bar(490.0, 11.0), sk_bar(360.0, 11.0)]
                                .spacing(10),
                        )
                        .width(Length::Fill)
                        .padding(16)
                        .style(|_| container::Style {
                            border: Border {
                                color: Color::from_rgb(0.84, 0.85, 0.87),
                                width: 1.0,
                                ..Default::default()
                            },
                            ..Default::default()
                        }),
                        sk_bar(530.0, 12.0),
                        sk_bar(495.0, 12.0),
                        sk_bar(340.0, 12.0),
                        container(
                            text(format!(
                                "Loading PDF page {} / {}...",
                                page_index + 1,
                                (*page_count).max(1)
                            ))
                            .size(13)
                            .color(pal.accent),
                        )
                        .center_x(Length::Fill)
                        .padding([12, 0]),
                    ]
                    .spacing(14),
                )
                .width(Length::Fixed(680.0))
                .padding([44, 52])
                .style(|_| container::Style {
                    background: Some(Background::Color(Color::WHITE)),
                    shadow: Shadow {
                        color: Color::from_rgba(0.0, 0.0, 0.0, 0.45),
                        offset: Vector::new(0.0, 6.0),
                        blur_radius: 20.0,
                    },
                    ..Default::default()
                });
                scrollable(container(sk_sheet).width(Length::Fill).center_x(Length::Fill).padding([20, 64]))
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .into()
            } else if let Some((handle, w, h)) = rendered {
                let page_card = container(
                    image(handle.clone())
                        .content_fit(ContentFit::Contain)
                        .width(Length::Fixed(*w as f32))
                        .height(Length::Fixed(*h as f32)),
                )
                .width(Length::Fixed(*w as f32))
                .height(Length::Fixed(*h as f32))
                .style(|_| container::Style {
                    background: Some(Background::Color(Color::WHITE)),
                    shadow: Shadow {
                        color: Color::from_rgba(0.0, 0.0, 0.0, 0.45),
                        offset: Vector::new(0.0, 6.0),
                        blur_radius: 20.0,
                    },
                    ..Default::default()
                });
                // NOTE: Never place `Length::Fill` inside `Direction::Both` (causes 0px horizontal collapse in iced 0.13).
                if *w <= 1020 {
                    scrollable(
                        container(page_card)
                            .width(Length::Fill)
                            .center_x(Length::Fill)
                            .padding([18, 64]),
                    )
                    .direction(scrollable::Direction::Vertical(
                        scrollable::Scrollbar::new().width(6).scroller_width(6),
                    ))
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .into()
                } else {
                    scrollable(container(page_card).width(Length::Shrink).padding([18, 64]))
                        .direction(scrollable::Direction::Both {
                            vertical: scrollable::Scrollbar::new().width(6).scroller_width(6),
                            horizontal: scrollable::Scrollbar::new().width(6).scroller_width(6),
                        })
                        .width(Length::Fill)
                        .height(Length::Fill)
                        .into()
                }
            } else {
                container(
                    text(error.as_deref().unwrap_or("Unable to render PDF page."))
                        .size(14)
                        .color(pal.text_muted),
                )
                .center_x(Length::Fill)
                .center_y(Length::Fill)
                .into()
            }
        }
        FilePreviewContent::RichDoc { blocks, .. } => {
            let ink = Color::from_rgb(0.07, 0.07, 0.08);
            let rule_col = Color::from_rgb(0.12, 0.12, 0.13);
            let render_doc_para = |p: &'a DocParagraph| -> Element<'a, UiMsg> {
                let font = iced::Font {
                    family: if p.monospace {
                        iced::font::Family::Monospace
                    } else {
                        iced::font::Family::Serif
                    },
                    weight: if p.bold {
                        iced::font::Weight::Bold
                    } else {
                        iced::font::Weight::Normal
                    },
                    style: if p.italic {
                        iced::font::Style::Italic
                    } else {
                        iced::font::Style::Normal
                    },
                    ..iced::Font::DEFAULT
                };
                let line_el: Element<'a, UiMsg> = if let Some(ref marker) = p.list_marker {
                    row![
                        text(marker)
                            .size(p.font_size)
                            .font(font)
                            .color(ink)
                            .width(Length::Fixed(22.0)),
                        text(&p.text)
                            .size(p.font_size)
                            .font(font)
                            .shaping(text::Shaping::Advanced)
                            .color(ink)
                            .width(Length::Fill),
                    ]
                    .spacing(4)
                    .align_y(Alignment::Start)
                    .into()
                } else {
                    text(&p.text)
                        .size(p.font_size)
                        .font(font)
                        .shaping(text::Shaping::Advanced)
                        .color(ink)
                        .align_x(match p.align {
                            DocAlign::Center => iced::alignment::Horizontal::Center,
                            DocAlign::Right => iced::alignment::Horizontal::Right,
                            DocAlign::Left => iced::alignment::Horizontal::Left,
                        })
                        .width(Length::Fill)
                        .into()
                };
                let mut p_col = column![
                    container(line_el).width(Length::Fill).padding(iced::Padding {
                        top: 0.0,
                        right: 0.0,
                        bottom: 0.0,
                        left: p.indent_px,
                    })
                ]
                .spacing(4)
                .width(Length::Fill);
                if p.bottom_rule {
                    p_col = p_col.push(
                        container(text(""))
                            .width(Length::Fill)
                            .height(Length::Fixed(1.5))
                            .style(move |_| container::Style {
                                background: Some(Background::Color(rule_col)),
                                ..Default::default()
                            }),
                    );
                }
                p_col.into()
            };

            let mut sheet_col = column![].spacing(8).width(Length::Fill);
            for block in blocks {
                match block {
                    DocBlock::Paragraph(p) => {
                        if !q_lower.is_empty() && !p.text.to_ascii_lowercase().contains(&q_lower) {
                            continue;
                        }
                        sheet_col = sheet_col.push(render_doc_para(p));
                    }
                    DocBlock::Table { rows } => {
                        let mut tbl_col = column![].spacing(0).width(Length::Fill);
                        for r in rows {
                            if !q_lower.is_empty()
                                && !r.iter().any(|cell| {
                                    cell.iter()
                                        .any(|p| p.text.to_ascii_lowercase().contains(&q_lower))
                                })
                            {
                                continue;
                            }
                            let mut tr_row = row![].spacing(0).width(Length::Fill);
                            for cell in r {
                                let mut cell_col = column![].spacing(3).width(Length::Fill);
                                for cp in cell {
                                    cell_col = cell_col.push(render_doc_para(cp));
                                }
                                tr_row = tr_row.push(
                                    container(cell_col)
                                        .width(Length::Fill)
                                        .padding([8, 12])
                                        .style(move |_| container::Style {
                                            background: Some(Background::Color(Color::WHITE)),
                                            border: Border {
                                                color: rule_col,
                                                width: 1.0,
                                                ..Default::default()
                                            },
                                            ..Default::default()
                                        }),
                                );
                            }
                            tbl_col = tbl_col.push(tr_row);
                        }
                        sheet_col = sheet_col.push(
                            container(tbl_col)
                                .width(Length::Fill)
                                .padding([6, 0]),
                        );
                    }
                }
            }

            // Crisp White A4 Microsoft Word paper sheet on dark preview stage.
            let paper = container(sheet_col)
                .width(Length::Fixed(816.0))
                .padding([48, 56])
                .style(|_| container::Style {
                    background: Some(Background::Color(Color::WHITE)),
                    shadow: Shadow {
                        color: Color::from_rgba(0.0, 0.0, 0.0, 0.48),
                        offset: Vector::new(0.0, 6.0),
                        blur_radius: 22.0,
                    },
                    ..Default::default()
                });
            scrollable(
                container(paper)
                    .width(Length::Fill)
                    .center_x(Length::Fill)
                    .padding([22, 64]),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
        }
        FilePreviewContent::Text { lines, monospace, subtitle, .. } => {
            let font = if *monospace {
                iced::Font::MONOSPACE
            } else {
                iced::Font::DEFAULT
            };
            let mut list = column![
                text(subtitle).size(11).color(pal.text_muted),
            ]
            .spacing(if *monospace { 3 } else { 8 });
            for (idx, line) in lines.iter().enumerate() {
                if !q_lower.is_empty() && !line.to_ascii_lowercase().contains(&q_lower) {
                    continue;
                }
                if *monospace {
                    list = list.push(
                        row![
                            text(format!("{:>4}", idx + 1))
                                .size(11)
                                .font(iced::Font::MONOSPACE)
                                .color(pal.text_muted)
                                .width(Length::Fixed(38.0)),
                            text(line)
                                .size(12)
                                .font(font)
                                .shaping(text::Shaping::Advanced)
                                .color(pal.text_primary),
                        ]
                        .spacing(10),
                    );
                } else {
                    list = list.push(
                        text(line)
                            .size(14)
                            .shaping(text::Shaping::Advanced)
                            .color(pal.text_primary),
                    );
                }
            }
            scrollable(
                container(
                    container(list)
                        .max_width(880.0)
                        .width(Length::Fill)
                        .padding(24)
                        .style(move |_| container::Style {
                            background: Some(Background::Color(pal.bg_list)),
                            border: Border {
                                color: pal.border_subtle,
                                width: 1.0,
                                radius: 10.0.into(),
                            },
                            ..Default::default()
                        }),
                )
                .center_x(Length::Fill)
                .padding(24),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
        }
        FilePreviewContent::Spreadsheet { sheets, active_sheet } => {
            let excel_green = Color::from_rgb(0.129, 0.451, 0.275);
            let grid_border = Color::from_rgb(0.82, 0.84, 0.86);
            let hdr_bg = Color::from_rgb(0.945, 0.953, 0.961);
            let ink = Color::from_rgb(0.09, 0.09, 0.10);
            let tabs = row(sheets.iter().enumerate().map(|(i, (sname, _))| {
                let active = i == *active_sheet;
                button(
                    text(sname)
                        .size(12)
                        .color(if active { Color::WHITE } else { pal.text_primary }),
                )
                .padding([6, 12])
                .style(move |_t, _s| button::Style {
                    background: Some(Background::Color(if active {
                        excel_green
                    } else {
                        pal.bg_chrome
                    })),
                    text_color: if active { Color::WHITE } else { pal.text_primary },
                    border: Border {
                        color: if active { excel_green } else { pal.border_subtle },
                        width: 1.0,
                        radius: 6.0.into(),
                    },
                    ..Default::default()
                })
                .on_press(UiMsg::SelectPreviewSheet(i))
                .into()
            }))
            .spacing(6);

            let mut table_col = column![].spacing(0);
            if let Some((_, rows)) = sheets.get(*active_sheet) {
                let max_cols = rows.iter().map(|r| r.len()).max().unwrap_or(0);
                if max_cols > 0 {
                    let mut col_hdr = row![
                        container(text("#").size(11).color(Color::from_rgb(0.42, 0.45, 0.48)))
                            .center_x(Length::Fixed(42.0))
                            .padding([6, 4])
                            .style(move |_| container::Style {
                                background: Some(Background::Color(hdr_bg)),
                                border: Border { color: grid_border, width: 0.5, ..Default::default() },
                                ..Default::default()
                            })
                    ]
                    .spacing(0);
                    for c_idx in 0..max_cols {
                        let col_letter = ((b'A' + (c_idx % 26) as u8) as char).to_string();
                        col_hdr = col_hdr.push(
                            container(
                                text(col_letter)
                                    .size(11)
                                    .font(iced::Font {
                                        weight: iced::font::Weight::Bold,
                                        ..iced::Font::DEFAULT
                                    })
                                    .color(Color::from_rgb(0.32, 0.35, 0.38)),
                            )
                            .center_x(Length::Fixed(148.0))
                            .padding([6, 8])
                            .style(move |_| container::Style {
                                background: Some(Background::Color(hdr_bg)),
                                border: Border { color: grid_border, width: 0.5, ..Default::default() },
                                ..Default::default()
                            }),
                        );
                    }
                    table_col = table_col.push(col_hdr);
                }
                for (r_idx, r) in rows.iter().enumerate() {
                    if r_idx > 0
                        && !q_lower.is_empty()
                        && !r.iter().any(|c| c.to_ascii_lowercase().contains(&q_lower))
                    {
                        continue;
                    }
                    let is_hdr = r_idx == 0;
                    let row_bg = if is_hdr { Color::from_rgb(0.92, 0.96, 0.93) } else { Color::WHITE };
                    let mut cells = row![
                        container(text(format!("{}", r_idx + 1)).size(11).color(Color::from_rgb(0.42, 0.45, 0.48)))
                            .center_x(Length::Fixed(42.0))
                            .padding([6, 4])
                            .style(move |_| container::Style {
                                background: Some(Background::Color(hdr_bg)),
                                border: Border { color: grid_border, width: 0.5, ..Default::default() },
                                ..Default::default()
                            })
                    ]
                    .spacing(0);
                    for c_idx in 0..max_cols {
                        let cell = r.get(c_idx).map(String::as_str).unwrap_or("");
                        cells = cells.push(
                            container(
                                text(cell)
                                    .size(12)
                                    .font(iced::Font {
                                        weight: if is_hdr {
                                            iced::font::Weight::Bold
                                        } else {
                                            iced::font::Weight::Normal
                                        },
                                        ..iced::Font::DEFAULT
                                    })
                                    .shaping(text::Shaping::Advanced)
                                    .color(ink),
                            )
                            .width(Length::Fixed(148.0))
                            .padding([6, 8])
                            .style(move |_| container::Style {
                                background: Some(Background::Color(row_bg)),
                                border: Border { color: grid_border, width: 0.5, ..Default::default() },
                                ..Default::default()
                            }),
                        );
                    }
                    table_col = table_col.push(cells);
                }
            }
            column![
                container(tabs).padding([10, 20]),
                scrollable(container(table_col).padding([8, 20]))
                    .direction(scrollable::Direction::Both {
                        vertical: scrollable::Scrollbar::new().width(6).scroller_width(6),
                        horizontal: scrollable::Scrollbar::new().width(6).scroller_width(6),
                    })
                    .width(Length::Fill)
                    .height(Length::Fill),
            ]
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
        }
        FilePreviewContent::Slides { slides, active_slide } => {
            let ink = Color::from_rgb(0.10, 0.11, 0.12);
            let ppt_accent = Color::from_rgb(0.82, 0.27, 0.15);
            let slide_card: Element<'a, UiMsg> = if let Some((title, bullets)) = slides.get(*active_slide) {
                let mut sc = column![
                    text(title)
                        .size(24)
                        .font(iced::Font {
                            weight: iced::font::Weight::Bold,
                            ..iced::Font::DEFAULT
                        })
                        .shaping(text::Shaping::Advanced)
                        .color(ink),
                    container(text(""))
                        .width(Length::Fixed(72.0))
                        .height(Length::Fixed(3.0))
                        .style(move |_| container::Style {
                            background: Some(Background::Color(ppt_accent)),
                            ..Default::default()
                        }),
                ]
                .spacing(14);
                for b in bullets {
                    sc = sc.push(
                        text(format!("•  {b}"))
                            .size(16)
                            .shaping(text::Shaping::Advanced)
                            .color(ink),
                    );
                }
                container(
                    column![
                        scrollable(sc).height(Length::Fill),
                        container(
                            text(format!("{} / {}", active_slide + 1, slides.len()))
                                .size(11)
                                .color(Color::from_rgb(0.45, 0.47, 0.50)),
                        )
                        .width(Length::Fill)
                        .align_x(Alignment::End),
                    ]
                    .spacing(8),
                )
                .width(Length::Fixed(860.0))
                .height(Length::Fixed(490.0))
                .padding([40, 52])
                .style(|_| container::Style {
                    background: Some(Background::Color(Color::WHITE)),
                    border: Border {
                        color: Color::from_rgb(0.85, 0.86, 0.88),
                        width: 1.0,
                        radius: 4.0.into(),
                    },
                    shadow: Shadow {
                        color: Color::from_rgba(0.0, 0.0, 0.0, 0.48),
                        offset: Vector::new(0.0, 8.0),
                        blur_radius: 24.0,
                    },
                    ..Default::default()
                })
                .into()
            } else {
                text("No slides available.").size(14).color(pal.text_muted).into()
            };
            container(slide_card)
                .center_x(Length::Fill)
                .center_y(Length::Fill)
                .padding(24)
                .width(Length::Fill)
                .height(Length::Fill)
                .into()
        }
        FilePreviewContent::Archive {
            entries,
            total_files,
            total_uncompressed,
        } => {
            let mut list = column![
                text(format!(
                    "{total_files} entries · {} uncompressed",
                    crate::types::format_file_size(*total_uncompressed)
                ))
                .size(12)
                .color(pal.text_muted),
            ]
            .spacing(4);
            for (ename, raw_sz, comp_sz) in entries {
                if !q_lower.is_empty() && !ename.to_ascii_lowercase().contains(&q_lower) {
                    continue;
                }
                list = list.push(
                    container(
                        row![
                            text(ename)
                                .size(12)
                                .font(iced::Font::MONOSPACE)
                                .color(pal.text_primary)
                                .width(Length::Fill),
                            text(format!(
                                "{} ({} packed)",
                                crate::types::format_file_size(*raw_sz),
                                crate::types::format_file_size(*comp_sz)
                            ))
                            .size(11)
                            .color(pal.text_muted),
                        ]
                        .align_y(Alignment::Center)
                        .spacing(10),
                    )
                    .padding([6, 10])
                    .style(move |_| container::Style {
                        background: Some(Background::Color(pal.bg_card_inner)),
                        border: Border { radius: 6.0.into(), ..Default::default() },
                        ..Default::default()
                    }),
                );
            }
            scrollable(
                container(container(list).max_width(820.0).width(Length::Fill))
                    .center_x(Length::Fill)
                    .padding(24),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
        }
        FilePreviewContent::BinaryInfo {
            detected_type,
            sha256,
            hex_lines,
        } => {
            let mut col = column![
                text(format!("Detected format: {detected_type}"))
                    .size(14)
                    .color(pal.text_primary),
                text(format!("SHA-256: {sha256}"))
                    .size(11)
                    .font(iced::Font::MONOSPACE)
                    .color(pal.text_muted),
                text("Header Hex Preview (first 1 KiB):")
                    .size(12)
                    .color(pal.accent),
            ]
            .spacing(8);
            for hl in hex_lines {
                col = col.push(
                    text(hl)
                        .size(11)
                        .font(iced::Font::MONOSPACE)
                        .color(pal.text_primary),
                );
            }
            scrollable(
                container(
                    container(col)
                        .max_width(860.0)
                        .width(Length::Fill)
                        .padding(24)
                        .style(move |_| container::Style {
                            background: Some(Background::Color(pal.bg_list)),
                            border: Border {
                                color: pal.border_subtle,
                                width: 1.0,
                                radius: 10.0.into(),
                            },
                            ..Default::default()
                        }),
                )
                .center_x(Length::Fill)
                .padding(24),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
        }
    };

    let mut header_col = column![
        container(top_bar)
            .width(Length::Fill)
            .padding([8, 16])
            .style(move |_| container::Style {
                background: Some(Background::Color(Color::from_rgb(0.086, 0.090, 0.094))),
                border: Border {
                    color: pal.border_subtle,
                    width: 1.0,
                    ..Default::default()
                },
                ..Default::default()
            }),
    ];
    if fp.search_open {
        header_col = header_col.push(
            container(
                row![
                    icons::icon(icons::SEARCH, 14.0, pal.text_muted),
                    text_input("Find in document...", &fp.search_query)
                        .on_input(UiMsg::FilePreviewSearchChanged)
                        .padding([6, 10])
                        .size(12)
                        .width(Length::Fixed(320.0))
                        .style(move |_t, s| input_style(pal, s)),
                    button(icons::icon(icons::CLOSE, 13.0, pal.text_muted))
                        .padding(5)
                        .style(move |_t, s| ghost_btn(pal, s))
                        .on_press(UiMsg::ToggleFilePreviewSearch),
                ]
                .align_y(Alignment::Center)
                .spacing(8),
            )
            .width(Length::Fill)
            .align_x(Alignment::End)
            .padding([6, 18])
            .style(move |_| container::Style {
                background: Some(Background::Color(pal.bg_chrome)),
                border: Border {
                    color: pal.border_subtle,
                    width: 1.0,
                    ..Default::default()
                },
                ..Default::default()
            }),
        );
    }

    let mut stage_layers: Vec<Element<'a, UiMsg>> = vec![body];

    // Floating bottom-right vertical page & zoom pill (matching Screenshot 2).
    let floating_pill: Option<Element<'a, UiMsg>> = match &fp.content {
        FilePreviewContent::Pdf { page_index, page_count, .. } if *page_count > 0 => {
            let pill_col = column![
                container(text(format!("{}", page_index + 1)).size(11).color(pal.text_primary))
                    .center_x(Length::Fixed(26.0))
                    .center_y(Length::Fixed(24.0))
                    .style(move |_| container::Style {
                        background: Some(Background::Color(Color::from_rgba(1.0, 1.0, 1.0, 0.08))),
                        border: Border {
                            color: pal.border_subtle,
                            width: 1.0,
                            radius: 5.0.into(),
                        },
                        ..Default::default()
                    }),
                text(format!("{page_count}")).size(11).color(pal.text_muted),
                button(icons::icon(icons::CHEVRON_UP, 14.0, pal.text_primary))
                    .padding([5, 6])
                    .style(move |_t, s| ghost_btn(pal, s))
                    .on_press(UiMsg::StepPdfPage(-1)),
                button(icons::icon(icons::CHEVRON_DOWN, 14.0, pal.text_primary))
                    .padding([5, 6])
                    .style(move |_t, s| ghost_btn(pal, s))
                    .on_press(UiMsg::StepPdfPage(1)),
                container(text(""))
                    .width(Length::Fixed(24.0))
                    .height(Length::Fixed(1.0))
                    .style(move |_| container::Style {
                        background: Some(Background::Color(pal.border_subtle)),
                        ..Default::default()
                    }),
                button(icons::icon(icons::ZOOM_IN, 14.0, pal.text_primary))
                    .padding([5, 6])
                    .style(move |_t, s| ghost_btn(pal, s))
                    .on_press(UiMsg::ZoomPdfPreview(25)),
                button(icons::icon(icons::ZOOM_OUT, 14.0, pal.text_primary))
                    .padding([5, 6])
                    .style(move |_t, s| ghost_btn(pal, s))
                    .on_press(UiMsg::ZoomPdfPreview(-25)),
            ]
            .align_x(Alignment::Center)
            .spacing(5);
            Some(
                container(pill_col)
                    .width(Length::Fixed(40.0))
                    .padding([8, 4])
                    .style(move |_| container::Style {
                        background: Some(Background::Color(Color::from_rgba(0.125, 0.133, 0.141, 0.94))),
                        border: Border {
                            color: pal.border_subtle,
                            width: 1.0,
                            radius: 10.0.into(),
                        },
                        shadow: Shadow {
                            color: Color::from_rgba(0.0, 0.0, 0.0, 0.42),
                            offset: Vector::new(0.0, 4.0),
                            blur_radius: 14.0,
                        },
                        ..Default::default()
                    })
                    .into(),
            )
        }
        FilePreviewContent::Slides { slides, active_slide } if !slides.is_empty() => {
            let pill_col = column![
                container(text(format!("{}", active_slide + 1)).size(11).color(pal.text_primary))
                    .center_x(Length::Fixed(26.0))
                    .center_y(Length::Fixed(24.0))
                    .style(move |_| container::Style {
                        background: Some(Background::Color(Color::from_rgba(1.0, 1.0, 1.0, 0.08))),
                        border: Border {
                            color: pal.border_subtle,
                            width: 1.0,
                            radius: 5.0.into(),
                        },
                        ..Default::default()
                    }),
                text(format!("{}", slides.len())).size(11).color(pal.text_muted),
                button(icons::icon(icons::CHEVRON_UP, 14.0, pal.text_primary))
                    .padding([5, 6])
                    .style(move |_t, s| ghost_btn(pal, s))
                    .on_press(UiMsg::StepPreviewSlide(-1)),
                button(icons::icon(icons::CHEVRON_DOWN, 14.0, pal.text_primary))
                    .padding([5, 6])
                    .style(move |_t, s| ghost_btn(pal, s))
                    .on_press(UiMsg::StepPreviewSlide(1)),
            ]
            .align_x(Alignment::Center)
            .spacing(5);
            Some(
                container(pill_col)
                    .width(Length::Fixed(40.0))
                    .padding([8, 4])
                    .style(move |_| container::Style {
                        background: Some(Background::Color(Color::from_rgba(0.125, 0.133, 0.141, 0.94))),
                        border: Border {
                            color: pal.border_subtle,
                            width: 1.0,
                            radius: 10.0.into(),
                        },
                        ..Default::default()
                    })
                    .into(),
            )
        }
        _ => None,
    };

    if let Some(pill) = floating_pill {
        stage_layers.push(
            container(column![vertical_space(), row![horizontal_space(), pill]].padding([16, 18]))
                .width(Length::Fill)
                .height(Length::Fill)
                .into(),
        );
    }

    // Floating dropdown under "Edit PDF v" matching Screenshot 2's dark popover menu.
    if fp.show_edit_menu {
        let mut menu_col = column![].spacing(2).padding(6);
        if fp.copyable_text().is_some() {
            menu_col = menu_col.push(menu_item(
                pal,
                icons::COPY,
                "Copy document text",
                UiMsg::CopyFilePreviewText,
                pal.text_primary,
            ));
        }
        if is_pdf {
            menu_col = menu_col
                .push(menu_item(
                    pal,
                    icons::ZOOM_IN,
                    "Zoom in (+25%)",
                    UiMsg::ZoomPdfPreview(25),
                    pal.text_primary,
                ))
                .push(menu_item(
                    pal,
                    icons::ZOOM_OUT,
                    "Reset zoom (125%)",
                    UiMsg::ZoomPdfPreview(0),
                    pal.text_primary,
                ));
        }
        menu_col = menu_col
            .push(menu_item(
                pal,
                icons::DOWNLOAD,
                "Save a copy...",
                UiMsg::SaveMediaAs(fp.path.clone(), fp.file_name.clone()),
                pal.text_primary,
            ))
            .push(divider(pal))
            .push(
                button(
                    row![
                        icons::icon(icons::EXTERNAL_OPEN, 15.0, pal.text_primary),
                        column![
                            text("Open with...").size(12).color(pal.text_primary),
                            text("Opens the registered app for this file").size(10).color(pal.text_muted),
                        ]
                        .spacing(1)
                        .width(Length::Fill),
                    ]
                    .align_y(Alignment::Center)
                    .spacing(10),
                )
                .width(Length::Fill)
                .padding([8, 10])
                .style(move |_t, s| ghost_btn(pal, s))
                .on_press(UiMsg::OpenMediaFile(fp.path.clone())),
            )
            .push(
                button(
                    row![
                        icons::icon(icons::EDIT, 15.0, pal.text_muted),
                        column![
                            text("Choose another app...").size(12).color(pal.text_primary),
                            text("Pick an app from OS Open With dialog").size(10).color(pal.text_muted),
                        ]
                        .spacing(1)
                        .width(Length::Fill),
                    ]
                    .align_y(Alignment::Center)
                    .spacing(10),
                )
                .width(Length::Fill)
                .padding([8, 10])
                .style(move |_t, s| ghost_btn(pal, s))
                .on_press(UiMsg::OpenMediaFileWith(fp.path.clone())),
            );

        let popover = container(menu_col)
            .width(Length::Fixed(236.0))
            .style(move |_| popover_box(pal));
        stage_layers.push(
            container(
                column![
                    row![horizontal_space(), popover].padding(iced::Padding {
                        top: 6.0,
                        right: 210.0,
                        bottom: 0.0,
                        left: 0.0,
                    }),
                    vertical_space(),
                ],
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .into(),
        );
    }

    block_pointer(
        container(
            column![
                header_col,
                stack(stage_layers).width(Length::Fill).height(Length::Fill),
            ]
            .width(Length::Fill)
            .height(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .style(|_| container::Style {
            background: Some(Background::Color(Color::from_rgb(0.071, 0.075, 0.078))),
            ..Default::default()
        }),
    )
}

/// Full WhatsApp Web Pre-Send Media Editor overlay: large preview stage, Rotate 90°, HD toggle,
/// Send-as-Photo/Document switch, centered caption input, multi-file filmstrip with `+`, and circular Send.
pub fn view_media_composer_overlay<'a>(
    pal: Palette,
    items: &'a [PendingAttachment],
    active_idx: usize,
    active_tool: EditTool,
) -> Element<'a, UiMsg> {
    let Some(cur) = items.get(active_idx).or_else(|| items.first()) else {
        return container(text("")).into();
    };
    let att = &cur.attachment;
    let is_image = att.kind == MediaKind::Image;
    let can_toggle_kind = is_image
        || (att.kind == MediaKind::Document && crate::types::is_image_extension(&cur.src_path));
    let mut meta_parts = vec![format_file_size(att.file_size), att.extension_badge()];
    if let (Some(w), Some(h)) = (att.width, att.height) {
        meta_parts.insert(0, format!("{w}×{h}"));
    }
    let meta_line = meta_parts.join(" · ");

    let mut top_bar = row![
        button(icons::icon(icons::CLOSE, 18.0, pal.text_primary))
            .padding(8)
            .style(move |_t, s| ghost_btn(pal, s))
            .on_press(UiMsg::CancelPendingAttachment),
        horizontal_space(),
    ]
    .align_y(Alignment::Center)
    .spacing(8);

    if is_image {
        let tool_btn = |label: &'a str, tool: EditTool| {
            let active = active_tool == tool;
            button(
                text(label)
                    .size(12)
                    .color(if active { pal.on_accent } else { pal.text_primary }),
            )
            .padding([5, 10])
            .style(move |_t, s| button::Style {
                background: Some(Background::Color(if active {
                    pal.accent
                } else if matches!(s, button::Status::Hovered) {
                    pal.bg_hover
                } else {
                    pal.bg_chrome
                })),
                text_color: if active { pal.on_accent } else { pal.text_primary },
                border: Border {
                    color: if active { pal.accent } else { pal.border_subtle },
                    width: 1.0,
                    radius: 8.0.into(),
                },
                ..Default::default()
            })
            .on_press(UiMsg::SelectImageEditTool(if active { EditTool::None } else { tool }))
        };
        top_bar = top_bar
            .push(tool_btn("Crop", EditTool::Crop))
            .push(tool_btn("Blur / Redact", EditTool::BlurBrush))
            .push(tool_btn("Draw", EditTool::DrawPen))
            .push(tool_btn("Arrow", EditTool::HighlightArrow))
            .push(
                button(text("Rotate 90°").size(12).color(pal.text_primary))
                    .padding([6, 12])
                    .style(move |_t, s| ghost_btn(pal, s))
                    .on_press(UiMsg::RotatePendingImage),
            )
            .push(
                button(text("Undo").size(12).color(pal.text_muted))
                    .padding([5, 9])
                    .style(move |_t, s| ghost_btn(pal, s))
                    .on_press(UiMsg::UndoPendingImageEdit),
            )
            .push(
                button(text("Reset").size(12).color(pal.text_muted))
                    .padding([5, 9])
                    .style(move |_t, s| ghost_btn(pal, s))
                    .on_press(UiMsg::ResetPendingImageEdits),
            );
    }

    // WhatsApp HD Quality Toggle for BOTH Photos and Videos
    if matches!(att.kind, MediaKind::Image | MediaKind::Video) {
        top_bar = top_bar.push(
            button(
                text(if cur.hd { "HD · ON" } else { "HD · SD" })
                    .size(12)
                    .color(if cur.hd { pal.on_accent } else { pal.text_primary }),
            )
            .padding([5, 11])
            .style(move |_t, s| button::Style {
                background: Some(Background::Color(if cur.hd {
                    pal.accent
                } else if matches!(s, button::Status::Hovered) {
                    pal.bg_hover
                } else {
                    pal.bg_chrome
                })),
                text_color: if cur.hd { pal.on_accent } else { pal.text_primary },
                border: Border {
                    color: if cur.hd { pal.accent } else { pal.border_subtle },
                    width: 1.0,
                    radius: 8.0.into(),
                },
                ..Default::default()
            })
            .on_press(UiMsg::TogglePendingHd),
        );
    }

    if can_toggle_kind {
        top_bar = top_bar.push(
            button(
                text(if is_image {
                    "Sending as Photo"
                } else {
                    "Sending as Document"
                })
                .size(11)
                .color(pal.accent),
            )
            .padding([5, 11])
            .style(move |_t, s| ghost_btn(pal, s))
            .on_press(UiMsg::TogglePendingPhotoOrDoc),
        );
        if is_image {
            top_bar = top_bar.push(
                button(
                    row![
                        icons::icon(icons::STICKER_MAKER, 13.0, pal.accent),
                        text("Send as Sticker").size(11).color(pal.accent),
                    ]
                    .align_y(Alignment::Center)
                    .spacing(5),
                )
                .padding([5, 10])
                .style(move |_t, s| ghost_btn(pal, s))
                .on_press(UiMsg::SendPendingAsSticker),
            );
            top_bar = top_bar.push(
                button(text("Cutout BG").size(11).color(pal.text_primary))
                    .padding([5, 9])
                    .style(move |_t, s| ghost_btn(pal, s))
                    .on_press(UiMsg::ApplyPendingImageEdit(
                        crate::image_editor::ImageEditOp::StickerCutout { tolerance: 34 },
                    )),
            );
            top_bar = top_bar.push(
                button(text("Circle Mask").size(11).color(pal.text_primary))
                    .padding([5, 9])
                    .style(move |_t, s| ghost_btn(pal, s))
                    .on_press(UiMsg::ApplyPendingImageEdit(
                        crate::image_editor::ImageEditOp::CircleMask,
                    )),
            );
            if !cur.caption.trim().is_empty() {
                top_bar = top_bar.push(
                    button(text("Stamp Text").size(11).color(pal.accent))
                        .padding([5, 9])
                        .style(move |_t, s| ghost_btn(pal, s))
                        .on_press(UiMsg::ApplyPendingImageEdit(
                            crate::image_editor::ImageEditOp::TextLabel {
                                text: cur.caption.trim().to_string(),
                                x_norm: 0.5,
                                y_norm: 0.86,
                                color: [255, 255, 255, 255],
                            },
                        )),
                );
            }
        }
    }

    // (1) View-once toggle: WhatsApp protocol supports View Once on Photos, Videos, and Audio (not Documents)
    if matches!(att.kind, MediaKind::Image | MediaKind::Video | MediaKind::Audio) {
        if att.kind == MediaKind::Video {
            let is_ptv = cur.ptv;
            top_bar = top_bar.push(
                button(
                    text(if is_ptv { "Video Note (PTV) · ON" } else { "Video Note (PTV)" })
                        .size(11)
                        .color(if is_ptv { pal.on_accent } else { pal.text_primary }),
                )
                .padding([5, 10])
                .style(move |_t, s| {
                    if is_ptv {
                        primary_btn(pal, s)
                    } else {
                        ghost_btn(pal, s)
                    }
                })
                .on_press(UiMsg::TogglePendingPtv),
            );
        }
        let vo = cur.view_once;
        top_bar = top_bar.push(
            button(
                row![
                    container(text("1").size(10).color(if vo { pal.accent } else { pal.on_accent }))
                        .center_x(Length::Fixed(16.0))
                        .center_y(Length::Fixed(16.0))
                        .style(move |_| container::Style {
                            background: Some(Background::Color(if vo { pal.on_accent } else { pal.accent })),
                            border: Border { radius: 8.0.into(), ..Default::default() },
                            ..Default::default()
                        }),
                    text(if vo { "View once · ON" } else { "View once" })
                        .size(12)
                        .color(if vo { pal.on_accent } else { pal.text_primary }),
                ]
                .align_y(Alignment::Center)
                .spacing(6),
            )
            .padding([5, 11])
            .style(move |_t, s| button::Style {
                background: Some(Background::Color(if vo {
                    pal.accent
                } else if matches!(s, button::Status::Hovered) {
                    pal.bg_hover
                } else {
                    pal.bg_chrome
                })),
                text_color: if vo { pal.on_accent } else { pal.text_primary },
                border: Border {
                    color: if vo { pal.accent } else { pal.border_subtle },
                    width: 1.0,
                    radius: 10.0.into(),
                },
                ..Default::default()
            })
            .on_press(UiMsg::TogglePendingViewOnce),
        );
    }

    top_bar = top_bar
        .push(horizontal_space())
        .push(text(meta_line).size(12).color(pal.text_muted));

    let center_stage: Element<'a, UiMsg> = if let Some(h) = &cur.preview_handle {
        let preview_img = image(h.clone())
            .content_fit(ContentFit::Contain)
            .width(Length::Fill)
            .height(Length::Fill);
        let interactive: Element<'a, UiMsg> = if is_image && active_tool != EditTool::None {
            stack![
                preview_img,
                image_editor::image_editor_canvas(active_tool, pal.accent, UiMsg::ApplyPendingImageEdit),
            ]
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
        } else {
            preview_img.into()
        };
        container(interactive)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(24)
        .into()
    } else {
        let fname = att.file_name.as_deref().unwrap_or("Attachment");
        container(
            column![
                icons::icon(icons::DOCUMENT, 48.0, pal.accent),
                text(fname).size(16).color(pal.text_primary),
                text(format_file_size(att.file_size)).size(12).color(pal.text_muted),
            ]
            .align_x(Alignment::Center)
            .spacing(10),
        )
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    };

    let caption_bar = container(
        container(
            text_input("Add a caption", &cur.caption)
                .on_input(UiMsg::PendingCaptionChanged)
                .on_submit(UiMsg::SendPendingAttachment)
                .padding(10)
                .style(move |_t, _s| text_input::Style {
                    background: Background::Color(Color::TRANSPARENT),
                    border: Border::default(),
                    icon: pal.text_muted,
                    placeholder: pal.text_muted,
                    value: pal.text_primary,
                    selection: pal.accent_dim,
                }),
        )
        .max_width(560.0)
        .width(Length::Fill)
        .padding([0, 12])
        .style(move |_| container::Style {
            background: Some(Background::Color(pal.bg_chrome)),
            border: Border {
                color: pal.border_subtle,
                width: 1.0,
                radius: 22.0.into(),
            },
            ..Default::default()
        }),
    )
    .center_x(Length::Fill)
    .padding([8, 20]);

    let mut strip = row![].spacing(8).align_y(Alignment::Center);
    for (idx, item) in items.iter().enumerate() {
        let is_cur = idx == active_idx;
        let thumb: Element<'a, UiMsg> = if let Some(h) = &item.preview_handle {
            image(h.clone())
                .content_fit(ContentFit::Cover)
                .width(Length::Fixed(52.0))
                .height(Length::Fixed(52.0))
                .into()
        } else {
            container(icons::icon(
                if item.attachment.kind == MediaKind::Video {
                    icons::VIDEO
                } else {
                    icons::DOCUMENT
                },
                20.0,
                pal.text_muted,
            ))
                .center_x(Length::Fixed(52.0))
                .center_y(Length::Fixed(52.0))
                .into()
        };
        let badged_thumb: Element<'a, UiMsg> = if item.hd {
            stack![
                thumb,
                container(
                    container(text("HD").size(8).color(pal.on_accent))
                        .padding([1, 4])
                        .style(move |_| container::Style {
                            background: Some(Background::Color(pal.accent)),
                            border: Border { radius: 4.0.into(), ..Default::default() },
                            ..Default::default()
                        })
                )
                .align_x(Alignment::End)
                .align_y(Alignment::Start)
                .padding(2)
                .width(Length::Fixed(52.0))
                .height(Length::Fixed(52.0)),
            ]
            .width(Length::Fixed(52.0))
            .height(Length::Fixed(52.0))
            .into()
        } else {
            thumb
        };
        strip = strip.push(
            button(
                container(badged_thumb)
                    .width(Length::Fixed(52.0))
                    .height(Length::Fixed(52.0))
                    .clip(true)
                    .style(move |_| container::Style {
                        background: Some(Background::Color(pal.bg_card_inner)),
                        border: Border {
                            color: if is_cur { pal.accent } else { pal.border_subtle },
                            width: if is_cur { 2.5 } else { 1.0 },
                            radius: 8.0.into(),
                        },
                        ..Default::default()
                    }),
            )
            .padding(0)
            .style(|_t, _s| button::Style::default())
            .on_press(UiMsg::SelectPendingAttachment(idx)),
        );
    }
    strip = strip.push(
        button(
            container(text("+").size(22).color(pal.text_primary))
                .center_x(Length::Fixed(52.0))
                .center_y(Length::Fixed(52.0)),
        )
        .padding(0)
        .style(move |_t, s| button::Style {
            background: Some(Background::Color(if matches!(s, button::Status::Hovered) {
                pal.bg_hover
            } else {
                pal.bg_chrome
            })),
            text_color: pal.text_primary,
            border: Border {
                color: pal.border_subtle,
                width: 1.0,
                radius: 8.0.into(),
            },
            ..Default::default()
        })
        .on_press(UiMsg::AddMorePendingMedia),
    );
    if items.len() > 1 {
        strip = strip.push(
            text(format!("{}/{}", active_idx + 1, items.len()))
                .size(11)
                .color(pal.text_muted),
        );
        if active_idx > 0 {
            strip = strip.push(
                button(icons::icon(icons::CHEVRON_LEFT, 14.0, pal.text_primary))
                    .padding([6, 8])
                    .style(move |_t, s| ghost_btn(pal, s))
                    .on_press(UiMsg::ReorderPendingAttachment(-1)),
            );
        }
        if active_idx + 1 < items.len() {
            strip = strip.push(
                button(icons::icon(icons::CHEVRON_RIGHT, 14.0, pal.text_primary))
                    .padding([6, 8])
                    .style(move |_t, s| ghost_btn(pal, s))
                    .on_press(UiMsg::ReorderPendingAttachment(1)),
            );
        }
        strip = strip.push(
            button(text("Remove").size(11).color(pal.danger))
                .padding([6, 10])
                .style(move |_t, s| ghost_btn(pal, s))
                .on_press(UiMsg::RemovePendingAttachment(active_idx)),
        );
    }

    let send_btn = button(
        container(icons::icon(icons::SEND, 20.0, pal.on_accent))
            .center_x(Length::Fixed(46.0))
            .center_y(Length::Fixed(46.0)),
    )
    .padding(0)
    .style(move |_t, s| button::Style {
        background: Some(Background::Color(if matches!(s, button::Status::Hovered) {
            Color { a: 0.88, ..pal.accent }
        } else {
            pal.accent
        })),
        text_color: pal.on_accent,
        border: Border {
            radius: 23.0.into(),
            ..Default::default()
        },
        ..Default::default()
    })
    .on_press(UiMsg::SendPendingAttachment);

    let bottom_strip = container(
        row![
            container(
                scrollable(container(strip).width(Length::Shrink).padding([2, 4]))
                    .direction(scrollable::Direction::Horizontal(
                        scrollable::Scrollbar::new().width(4).scroller_width(4),
                    ))
                    .width(Length::Shrink),
            )
            .center_x(Length::Fill)
            .width(Length::Fill),
            send_btn,
        ]
        .align_y(Alignment::Center)
        .spacing(12),
    )
    .width(Length::Fill)
    .padding([10, 22])
    .style(move |_| container::Style {
        background: Some(Background::Color(pal.bg_chrome)),
        border: Border {
            color: pal.border_subtle,
            width: 1.0,
            ..Default::default()
        },
        ..Default::default()
    });

    block_pointer(
        container(
            column![
                container(top_bar)
                    .width(Length::Fill)
                    .padding([10, 18])
                    .style(move |_| container::Style {
                        background: Some(Background::Color(pal.bg_chrome)),
                        border: Border {
                            color: pal.border_subtle,
                            width: 1.0,
                            ..Default::default()
                        },
                        ..Default::default()
                    }),
                center_stage,
                caption_bar,
                bottom_strip,
            ]
            .width(Length::Fill)
            .height(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| container::Style {
            background: Some(Background::Color(Color::from_rgba(
                pal.bg_app.r,
                pal.bg_app.g,
                pal.bg_app.b,
                0.98,
            ))),
            ..Default::default()
        }),
    )
}

/// WhatsApp Web drag-and-drop file hover dropzone overlay.
pub fn view_file_dropzone_overlay<'a>(pal: Palette, staged_count: usize) -> Element<'a, UiMsg> {
    let subtitle = if staged_count > 0 {
        format!("Drop to add to staging carousel ({staged_count} file(s) queued)")
    } else {
        "Drop photos, videos, or documents to stage & send".to_string()
    };
    container(
        container(
            column![
                container(icons::icon(icons::ATTACH, 30.0, pal.on_accent))
                    .center_x(Length::Fixed(64.0))
                    .center_y(Length::Fixed(64.0))
                    .style(move |_| container::Style {
                        background: Some(Background::Color(pal.accent)),
                        border: Border { radius: 32.0.into(), ..Default::default() },
                        ..Default::default()
                    }),
                text("Drop files here")
                    .size(20)
                    .font(iced::Font {
                        weight: iced::font::Weight::Semibold,
                        ..iced::Font::DEFAULT
                    })
                    .color(pal.text_primary),
                text(subtitle).size(13).color(pal.text_muted),
            ]
            .align_x(Alignment::Center)
            .spacing(12),
        )
        .padding([36, 56])
        .style(move |_| container::Style {
            background: Some(Background::Color(pal.bg_popover)),
            border: Border {
                color: pal.accent,
                width: 2.0,
                radius: 18.0.into(),
            },
            shadow: Shadow {
                color: Color::from_rgba(0.0, 0.0, 0.0, 0.45),
                offset: Vector::new(0.0, 12.0),
                blur_radius: 28.0,
            },
            ..Default::default()
        }),
    )
    .center_x(Length::Fill)
    .center_y(Length::Fill)
    .width(Length::Fill)
    .height(Length::Fill)
    .style(|_| container::Style {
        background: Some(Background::Color(Color::from_rgba(0.04, 0.05, 0.06, 0.72))),
        ..Default::default()
    })
    .into()
}

/// WhatsApp Web Sticker Preview modal: centered large sticker + "Add to Favorites" / "Remove from Favorites" pill.
pub fn view_sticker_preview_overlay<'a>(
    pal: Palette,
    st: &'a StickerPreview,
    is_favorite: bool,
) -> Element<'a, UiMsg> {
    let pill_fg = if is_favorite { pal.danger } else { pal.accent };
    let pill_label = if is_favorite {
        "Remove from Favorites"
    } else {
        "Add to Favorites"
    };

    let card = container(
        column![
            row![
                horizontal_space(),
                button(icons::icon(icons::CLOSE, 17.0, pal.text_muted))
                    .padding(6)
                    .style(move |_t, s| ghost_btn(pal, s))
                    .on_press(UiMsg::CloseStickerPreview),
            ]
            .align_y(Alignment::Center),
            container(
                image(st.handle.clone())
                    .content_fit(ContentFit::Contain)
                    .width(Length::Fixed(220.0))
                    .height(Length::Fixed(220.0)),
            )
            .center_x(Length::Fill)
            .padding([8, 20]),
            container(
                button(text(pill_label).size(13).color(pill_fg))
                    .padding([9, 24])
                    .style(move |_t, s| button::Style {
                        background: Some(Background::Color(if matches!(s, button::Status::Hovered) {
                            pal.bg_hover
                        } else {
                            pal.bg_chrome
                        })),
                        text_color: pill_fg,
                        border: Border {
                            color: pal.border_subtle,
                            width: 1.0,
                            radius: 20.0.into(),
                        },
                        ..Default::default()
                    })
                    .on_press(UiMsg::ToggleFavoriteSticker),
            )
            .center_x(Length::Fill)
            .padding([12, 0]),
        ]
        .align_x(Alignment::Center)
        .spacing(8),
    )
    .width(Length::Fixed(320.0))
    .padding(14)
    .style(move |_| popover_box(pal));

    container(card)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

/// WhatsApp Web empty-chat-area right-click menu ("Select messages" / "Close chat") anchored at cursor.
pub fn view_chat_area_context_menu_overlay<'a>(
    pal: Palette,
    anchor_x: f32,
    anchor_y: f32,
    win_w: f32,
    win_h: f32,
) -> Element<'a, UiMsg> {
    let clamped_x = anchor_x.min((win_w - 220.0).max(16.0)).max(16.0);
    let clamped_y = anchor_y.min((win_h - 116.0).max(16.0)).max(16.0);
    let items = column![
        menu_item(
            pal,
            icons::CHECK_ALL,
            "Select messages",
            UiMsg::ToggleMultiSelectMode,
            pal.text_primary,
        ),
        menu_item(
            pal,
            icons::CLOSE,
            "Close chat",
            UiMsg::CloseChat,
            pal.text_primary,
        ),
    ]
    .spacing(2)
    .padding(8);

    container(
        container(items)
            .width(Length::Fixed(196.0))
            .style(move |_| popover_box(pal)),
    )
    .padding(iced::Padding {
        top: clamped_y,
        right: 0.0,
        bottom: 0.0,
        left: clamped_x,
    })
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

/// Right-click context menu for any chat row in the sidebar.
pub fn view_chat_context_menu_overlay<'a>(
    pal: Palette,
    chat: &'a ChatRow,
    anchor_x: f32,
    anchor_y: f32,
    win_w: f32,
    win_h: f32,
) -> Element<'a, UiMsg> {
    let jid = chat.jid.clone();
    let is_muted = chat.muted_until > 0;
    let clean_title = if chat.name.contains('@') || chat.name.trim().is_empty() {
        formatting::format_jid_human(chat.jid.as_str())
    } else {
        chat.name.clone()
    };
    let items = column![
        text(clean_title)
            .size(13)
            .shaping(text::Shaping::Advanced)
            .color(pal.accent),
        divider(pal),
        menu_item(
            pal,
            icons::PIN,
            if chat.pinned { "Unpin chat" } else { "Pin chat" },
            UiMsg::TogglePinChat(jid.clone()),
            pal.text_primary,
        ),
        menu_item(
            pal,
            if is_muted { icons::BELL } else { icons::MUTE },
            if is_muted { "Unmute notifications" } else { "Mute for 8 hours" },
            UiMsg::SetChatMuteDuration(
                jid.clone(),
                if is_muted { MuteDuration::Unmute } else { MuteDuration::Hours8 },
            ),
            pal.text_primary,
        ),
        menu_item(
            pal,
            icons::MUTE,
            "Mute for 1 week",
            UiMsg::SetChatMuteDuration(jid.clone(), MuteDuration::Week1),
            pal.text_primary,
        ),
        menu_item(
            pal,
            icons::MUTE,
            "Mute always",
            UiMsg::SetChatMuteDuration(jid.clone(), MuteDuration::Always),
            pal.text_primary,
        ),
        menu_item(
            pal,
            icons::CHATS,
            if chat.unread > 0 { "Mark as read" } else { "Mark as unread" },
            UiMsg::ToggleChatUnread(jid.clone()),
            pal.text_primary,
        ),
        menu_item(
            pal,
            icons::ARCHIVE,
            if chat.archived { "Unarchive chat" } else { "Archive chat" },
            UiMsg::ToggleArchiveChat(jid.clone()),
            pal.text_primary,
        ),
        menu_item(
            pal,
            icons::STAR,
            if chat.favorite { "Remove from Favorites" } else { "Add to Favorites" },
            UiMsg::ToggleFavoriteChat(jid.clone()),
            pal.text_primary,
        ),
    ]
    .spacing(3)
    .padding(10);

    let clamped_x = anchor_x.min((win_w - 264.0).max(16.0)).max(16.0);
    let clamped_y = anchor_y.min((win_h - 320.0).max(16.0)).max(16.0);
    container(
        container(items)
            .width(Length::Fixed(248.0))
            .style(move |_| popover_box(pal)),
    )
    .padding(iced::Padding {
        top: clamped_y,
        right: 0.0,
        bottom: 0.0,
        left: clamped_x,
    })
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

fn modal_footer<'a>(pal: Palette, submit_label: &'a str, submit_msg: UiMsg) -> Element<'a, UiMsg> {
    row![
        horizontal_space(),
        button(text("Cancel").size(12).color(pal.text_muted))
            .padding([7, 14])
            .style(move |_t, s| ghost_btn(pal, s))
            .on_press(UiMsg::OpenInlineModal(InlineModal::None)),
        button(text(submit_label).size(12).color(pal.on_accent))
            .padding([7, 16])
            .style(move |_t, s| primary_btn(pal, s))
            .on_press(submit_msg),
    ]
    .spacing(8)
    .into()
}

fn floating_card<'a>(
    pal: Palette,
    inner: impl Into<Element<'a, UiMsg>>,
    w: f32,
    h: f32,
) -> Element<'a, UiMsg> {
    container(inner)
        .width(Length::Fixed(w))
        .height(Length::Fixed(h))
        .clip(true)
        .style(move |_| popover_box(pal))
        .into()
}

fn popover_box(pal: Palette) -> container::Style {
    container::Style {
        background: Some(Background::Color(pal.bg_popover)),
        border: Border {
            color: pal.border_subtle,
            width: 1.0,
            radius: 14.0.into(),
        },
        shadow: Shadow {
            color: Color::from_rgba(0.0, 0.0, 0.0, 0.36),
            offset: Vector::new(0.0, 8.0),
            blur_radius: 22.0,
        },
        ..Default::default()
    }
}

fn divider<'a>(pal: Palette) -> Element<'a, UiMsg> {
    container(text(""))
        .width(Length::Fill)
        .height(1)
        .style(move |_| container::Style {
            background: Some(Background::Color(pal.border_subtle)),
            ..Default::default()
        })
        .into()
}

fn menu_item<'a>(
    pal: Palette,
    svg_bytes: &'static [u8],
    label: &'a str,
    msg: UiMsg,
    fg: Color,
) -> Element<'a, UiMsg> {
    button(
        row![
            icons::icon(svg_bytes, 16.0, fg),
            text(label).size(13).color(fg),
        ]
        .align_y(Alignment::Center)
        .spacing(12),
    )
    .width(Length::Fill)
    .padding([8, 12])
    .style(move |_t, s| ghost_btn(pal, s))
    .on_press(msg)
    .into()
}

fn attach_row<'a>(
    pal: Palette,
    svg_bytes: &'static [u8],
    icon_color: Color,
    label: &'a str,
    msg: UiMsg,
) -> Element<'a, UiMsg> {
    button(
        row![
            icons::icon(svg_bytes, 18.0, icon_color),
            text(label).size(13).color(pal.text_primary),
        ]
        .align_y(Alignment::Center)
        .spacing(12),
    )
    .width(Length::Fill)
    .padding([8, 12])
    .style(move |_t, s| ghost_btn(pal, s))
    .on_press(msg)
    .into()
}

fn picker_tab<'a>(
    pal: Palette,
    label: &'a str,
    mode: PickerMode,
    active: PickerMode,
) -> Element<'a, UiMsg> {
    let is_active = mode == active;
    button(text(label).size(12).color(if is_active { pal.accent } else { pal.text_muted }))
        .padding([6, 16])
        .style(move |_t, s| button::Style {
            background: Some(Background::Color(if is_active {
                pal.accent_dim
            } else if matches!(s, button::Status::Hovered) {
                pal.bg_hover
            } else {
                pal.bg_chrome
            })),
            text_color: if is_active { pal.accent } else { pal.text_muted },
            border: Border {
                radius: 14.0.into(),
                ..Default::default()
            },
            ..Default::default()
        })
        .on_press(UiMsg::SelectPickerMode(mode))
        .into()
}

fn ghost_btn(pal: Palette, status: button::Status) -> button::Style {
    let bg = if matches!(status, button::Status::Hovered | button::Status::Pressed) {
        pal.bg_hover
    } else {
        Color::TRANSPARENT
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color: pal.text_primary,
        border: Border {
            radius: 10.0.into(),
            ..Default::default()
        },
        ..Default::default()
    }
}

fn primary_btn(pal: Palette, status: button::Status) -> button::Style {
    let bg = match status {
        button::Status::Hovered | button::Status::Pressed => Color { a: 0.88, ..pal.accent },
        _ => pal.accent,
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color: pal.on_accent,
        border: Border {
            radius: 8.0.into(),
            ..Default::default()
        },
        ..Default::default()
    }
}

fn input_style(pal: Palette, status: text_input::Status) -> text_input::Style {
    text_input::Style {
        background: Background::Color(pal.bg_chrome),
        border: Border {
            color: if matches!(status, text_input::Status::Focused) {
                pal.accent
            } else {
                pal.border_subtle
            },
            width: 1.0,
            radius: 8.0.into(),
        },
        icon: pal.text_muted,
        placeholder: pal.text_muted,
        value: pal.text_primary,
        selection: pal.accent_dim,
    }
}

fn ease_out_cubic(t: f32) -> f32 {
    let clamped = t.clamp(0.0, 1.0);
    1.0 - (1.0 - clamped).powi(3)
}

/// Floating Picture-in-Picture mini-player for detached inline videos (bottom-right corner).
pub fn view_video_pip_overlay<'a>(
    pal: Palette,
    vp: &'a InlineVideoPlayer,
) -> Element<'a, UiMsg> {
    let frame_view: Element<'a, UiMsg> = if let Some(h) = vp.current_handle() {
        image(h.clone())
            .content_fit(ContentFit::Contain)
            .width(Length::Fixed(312.0))
            .height(Length::Fixed(176.0))
            .into()
    } else {
        container(icons::icon(icons::VIDEO, 26.0, pal.text_muted))
            .center_x(Length::Fixed(312.0))
            .center_y(Length::Fixed(176.0))
            .into()
    };
    let pos = vp.position_secs();
    let dur = vp.duration_secs();
    let card = container(
        column![
            row![
                icons::icon(icons::VIDEO, 13.0, pal.accent),
                text(format!(
                    "PiP Video · {:02}:{:02} / {:02}:{:02}",
                    pos / 60,
                    pos % 60,
                    dur / 60,
                    dur % 60
                ))
                .size(11)
                .color(pal.text_primary),
                horizontal_space(),
                button(text("Dock").size(10).color(pal.accent))
                    .padding([2, 6])
                    .style(move |_t, s| ghost_btn(pal, s))
                    .on_press(UiMsg::ToggleVideoPip),
                button(icons::icon(icons::CLOSE, 13.0, pal.text_muted))
                    .padding(3)
                    .style(move |_t, s| ghost_btn(pal, s))
                    .on_press(UiMsg::CloseVideoPip),
            ]
            .align_y(Alignment::Center)
            .spacing(6),
            container(frame_view)
                .width(Length::Fixed(312.0))
                .height(Length::Fixed(176.0))
                .clip(true)
                .style(|_| container::Style {
                    background: Some(Background::Color(Color::from_rgb(0.03, 0.04, 0.05))),
                    border: Border { radius: 8.0.into(), ..Default::default() },
                    ..Default::default()
                }),
            slider(0.0..=1.0, vp.progress(), UiMsg::SeekVideo)
                .step(0.01_f32)
                .width(Length::Fixed(312.0)),
            row![
                button(
                    row![
                        icons::icon(
                            if vp.playing { icons::PAUSE } else { icons::PLAY },
                            12.0,
                            pal.on_accent
                        ),
                        text(if vp.playing { "Pause" } else { "Play" })
                            .size(11)
                            .color(pal.on_accent),
                    ]
                    .align_y(Alignment::Center)
                    .spacing(4),
                )
                .padding([4, 10])
                .style(move |_t, s| primary_btn(pal, s))
                .on_press(UiMsg::TogglePlayVideo(
                    MessageId::new(vp.id.clone()),
                    vp.path.clone(),
                )),
                button(
                    text(if vp.muted {
                        "Muted".to_string()
                    } else {
                        format!("Vol {}%", vp.volume_pct)
                    })
                    .size(10)
                    .color(pal.text_primary),
                )
                .padding([4, 8])
                .style(move |_t, s| ghost_btn(pal, s))
                .on_press(UiMsg::ToggleVideoMute),
                slider(
                    0u8..=100u8,
                    if vp.muted { 0 } else { vp.volume_pct },
                    UiMsg::SetVideoVolume
                )
                .width(Length::Fill),
            ]
            .align_y(Alignment::Center)
            .spacing(8),
        ]
        .spacing(6),
    )
    .width(Length::Fixed(332.0))
    .padding(10)
    .style(move |_| popover_box(pal));

    container(column![vertical_space(), row![horizontal_space(), card]].padding(18))
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn signal_quality_bars<'a>(pal: Palette, bars: u8) -> Element<'a, UiMsg> {
    let active = bars.clamp(1, 4);
    let color_ok = if active >= 3 {
        pal.accent
    } else if active == 2 {
        Color::from_rgb(0.95, 0.76, 0.25)
    } else {
        pal.danger
    };
    let mut r = row![].spacing(2).align_y(Alignment::End);
    for i in 1..=4u8 {
        let h = 4.0 + (i as f32 * 2.5);
        let c = if i <= active { color_ok } else { pal.border_subtle };
        r = r.push(
            container(text(""))
                .width(Length::Fixed(3.0))
                .height(Length::Fixed(h))
                .style(move |_| container::Style {
                    background: Some(Background::Color(c)),
                    border: Border { radius: 1.5.into(), ..Default::default() },
                    ..Default::default()
                }),
        );
    }
    r.into()
}

/// Floating VoIP Call HUD rendered non-intrusively at the top-right during incoming or active calls.
#[allow(clippy::too_many_arguments)]
pub fn view_call_hud_overlay<'a>(
    pal: Palette,
    incoming: Option<&'a IncomingCallOffer>,
    active: Option<&'a ActiveCallState>,
    remote_video_frame: Option<&'a image::Handle>,
    local_video_frame: Option<&'a image::Handle>,
    call_minimized: bool,
    pip_pos: (f32, f32),
    now_secs: i64,
    motion_phase: f32,
) -> Option<Element<'a, UiMsg>> {
    if let Some(offer) = incoming {
        let cid_acc = offer.call_id.clone();
        let cid_rej = offer.call_id.clone();
        let label = if offer.is_video {
            "Incoming video call"
        } else if offer.is_group {
            "Incoming group voice call"
        } else {
            "Incoming voice call"
        };
        let card = container(
            row![
                container(icons::icon(icons::CALLS, 20.0, pal.on_accent))
                    .center_x(Length::Fixed(40.0))
                    .center_y(Length::Fixed(40.0))
                    .style(move |_| container::Style {
                        background: Some(Background::Color(pal.accent)),
                        border: Border { radius: 20.0.into(), ..Default::default() },
                        ..Default::default()
                    }),
                column![
                    text(label).size(12).color(pal.accent),
                    text(crate::formatting::format_jid_human(&offer.from_jid))
                        .size(14)
                        .color(pal.text_primary),
                ]
                .spacing(2)
                .width(Length::Fill),
                button(text("Accept").size(12).color(pal.on_accent))
                    .padding([8, 14])
                    .style(move |_t, _s| button::Style {
                        background: Some(Background::Color(pal.accent)),
                        text_color: pal.on_accent,
                        border: Border { radius: 14.0.into(), ..Default::default() },
                        ..Default::default()
                    })
                    .on_press(UiMsg::AcceptIncomingCall(cid_acc)),
                button(text("Decline").size(12).color(Color::WHITE))
                    .padding([8, 14])
                    .style(move |_t, _s| button::Style {
                        background: Some(Background::Color(pal.danger)),
                        text_color: Color::WHITE,
                        border: Border { radius: 14.0.into(), ..Default::default() },
                        ..Default::default()
                    })
                    .on_press(UiMsg::RejectIncomingCall(cid_rej)),
            ]
            .align_y(Alignment::Center)
            .spacing(12),
        )
        .width(Length::Fixed(420.0))
        .padding([12, 16])
        .style(move |_| popover_box(pal));
        return Some(
            container(column![row![horizontal_space(), card], vertical_space()].padding(18))
                .width(Length::Fill)
                .height(Length::Fill)
                .into(),
        );
    }

    if let Some(call) = active {
        let elapsed = (now_secs - call.started_at).max(0);
        let timer = format!("{:02}:{:02}", elapsed / 60, elapsed % 60);
        let muted = call.muted;
        let hand = call.hand_raised;
        let sharing = call.screen_sharing;
        let approval = call.approval_required;
        let video_sending = call.video_sending;
        let peer_speaking = call.peer_speaking;
        let local_speaking = call.local_speaking;
        let next_source = match call.video_source_mode {
            VoipVideoSourceMode::Camera => VoipVideoSourceMode::ScreenShare,
            VoipVideoSourceMode::ScreenShare => VoipVideoSourceMode::Camera,
        };

        if call_minimized {
            let border_col = if peer_speaking || local_speaking {
                pal.accent
            } else {
                pal.border_subtle
            };
            let mut pip_col = column![
                mouse_area(
                    row![
                        container(icons::icon(icons::CALLS, 14.0, pal.on_accent))
                            .center_x(Length::Fixed(26.0))
                            .center_y(Length::Fixed(26.0))
                            .style(move |_| container::Style {
                                background: Some(Background::Color(pal.accent)),
                                border: Border { radius: 13.0.into(), ..Default::default() },
                                ..Default::default()
                            }),
                        column![
                            text(&call.peer_name).size(12).color(pal.text_primary),
                            row![
                                signal_quality_bars(pal, call.quality_bars),
                                text(format!(
                                    "{timer}{}",
                                    if peer_speaking {
                                        " · Speaking"
                                    } else if local_speaking {
                                        " · You"
                                    } else {
                                        ""
                                    }
                                ))
                                .size(10)
                                .color(pal.accent),
                            ]
                            .align_y(Alignment::Center)
                            .spacing(5),
                        ]
                        .spacing(1)
                        .width(Length::Fill),
                        button(text("Expand").size(10).color(pal.accent))
                            .padding([3, 7])
                            .style(move |_t, s| ghost_btn(pal, s))
                            .on_press(UiMsg::ToggleCallMinimized),
                    ]
                    .align_y(Alignment::Center)
                    .spacing(8),
                )
                .on_press(UiMsg::StartDragCallPip)
                .interaction(mouse::Interaction::Grab),
            ]
            .spacing(8);

            if let Some(vhandle) = remote_video_frame {
                pip_col = pip_col.push(
                    container(
                        image(vhandle.clone())
                            .content_fit(ContentFit::Cover)
                            .width(Length::Fill)
                            .height(Length::Fixed(132.0)),
                    )
                    .width(Length::Fill)
                    .height(Length::Fixed(132.0))
                    .clip(true)
                    .style(|_| container::Style {
                        background: Some(Background::Color(Color::from_rgb(0.04, 0.05, 0.06))),
                        border: Border { radius: 8.0.into(), ..Default::default() },
                        ..Default::default()
                    }),
                );
            }

            pip_col = pip_col.push(
                row![
                    button(icons::icon(
                        if muted { icons::MIC_OFF } else { icons::MIC },
                        14.0,
                        if muted { pal.danger } else { pal.text_primary },
                    ))
                    .padding([6, 10])
                    .style(move |_t, s| ghost_btn(pal, s))
                    .on_press(UiMsg::ToggleCallMute),
                    button(icons::icon(
                        if video_sending { icons::VIDEO_OFF } else { icons::VIDEO },
                        14.0,
                        if video_sending { pal.accent } else { pal.text_primary },
                    ))
                    .padding([6, 10])
                    .style(move |_t, s| ghost_btn(pal, s))
                    .on_press(if video_sending {
                        UiMsg::StopCallVideo
                    } else {
                        UiMsg::UpgradeCallToVideo
                    }),
                    horizontal_space(),
                    button(
                        row![
                            icons::icon(icons::PHONE_HANGUP, 13.0, Color::WHITE),
                            text("End").size(11).color(Color::WHITE),
                        ]
                        .align_y(Alignment::Center)
                        .spacing(4),
                    )
                    .padding([5, 10])
                    .style(move |_t, _s| button::Style {
                        background: Some(Background::Color(pal.danger)),
                        text_color: Color::WHITE,
                        border: Border { radius: 12.0.into(), ..Default::default() },
                        ..Default::default()
                    })
                    .on_press(UiMsg::HangupCall),
                ]
                .align_y(Alignment::Center)
                .spacing(6),
            );

            let pip_card = container(pip_col)
                .width(Length::Fixed(296.0))
                .padding([10, 12])
                .style(move |_| container::Style {
                    background: Some(Background::Color(pal.bg_popover)),
                    border: Border {
                        color: border_col,
                        width: if peer_speaking || local_speaking { 2.0 } else { 1.0 },
                        radius: 14.0.into(),
                    },
                    shadow: Shadow {
                        color: Color::from_rgba(0.0, 0.0, 0.0, 0.45),
                        offset: Vector::new(0.0, 8.0),
                        blur_radius: 22.0,
                    },
                    ..Default::default()
                });

            let left_pad = pip_pos.0.max(12.0);
            let top_pad = pip_pos.1.max(12.0);
            return Some(
                container(pip_card)
                    .padding(iced::Padding {
                        top: top_pad,
                        right: 0.0,
                        bottom: 0.0,
                        left: left_pad,
                    })
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .into(),
            );
        }

        let mut hud_col = column![
            row![
                stack![
                    crate::ui::canvas_fx::call_pulse_rings(
                        if peer_speaking { pal.accent } else { pal.text_muted },
                        motion_phase,
                        46.0,
                    ),
                    container(
                        container(icons::icon(icons::CALLS, 17.0, pal.on_accent))
                            .center_x(Length::Fixed(34.0))
                            .center_y(Length::Fixed(34.0))
                            .style(move |_| container::Style {
                                background: Some(Background::Color(pal.accent)),
                                border: Border {
                                    color: if peer_speaking { Color::WHITE } else { Color::TRANSPARENT },
                                    width: if peer_speaking { 2.0 } else { 0.0 },
                                    radius: 17.0.into(),
                                },
                                ..Default::default()
                            }),
                    )
                    .center_x(Length::Fixed(46.0))
                    .center_y(Length::Fixed(46.0)),
                ]
                .width(Length::Fixed(46.0))
                .height(Length::Fixed(46.0)),
                column![
                    text(&call.peer_name).size(14).color(pal.text_primary),
                    row![
                        signal_quality_bars(pal, call.quality_bars),
                        text(format!(
                            "{} · {timer}{}{}{}{}{}",
                            call.status_text,
                            if call.bitrate_kbps > 0 {
                                format!(" · {} kbps", call.bitrate_kbps)
                            } else if call.rtp_packets > 0 {
                                format!(" · {} pkts", call.rtp_packets)
                            } else {
                                String::new()
                            },
                            if call.packet_loss_pct > 2 {
                                format!(" · {}% loss", call.packet_loss_pct)
                            } else {
                                String::new()
                            },
                            if call.peer_muted { " · Peer muted" } else { "" },
                            if call.peer_hand_raised { " · Hand raised" } else { "" },
                            call.last_reaction
                                .as_deref()
                                .map(|r| format!(" · {r}"))
                                .unwrap_or_default()
                        ))
                        .size(11)
                        .color(pal.accent),
                    ]
                    .align_y(Alignment::Center)
                    .spacing(6),
                ]
                .spacing(2)
                .width(Length::Fill),
                button(text("Mini PiP").size(11).color(pal.text_muted))
                    .padding([6, 10])
                    .style(move |_t, s| ghost_btn(pal, s))
                    .on_press(UiMsg::ToggleCallMinimized),
                button(
                    row![
                        icons::icon(if muted { icons::MIC_OFF } else { icons::MIC }, 14.0, pal.text_primary),
                        text(if muted { "Unmute" } else { "Mute" }).size(12).color(pal.text_primary),
                    ]
                    .align_y(Alignment::Center)
                    .spacing(6),
                )
                .padding([7, 12])
                .style(move |_t, s| button::Style {
                    background: Some(Background::Color(if muted {
                        pal.accent_dim
                    } else if matches!(s, button::Status::Hovered) {
                        pal.bg_hover
                    } else {
                        pal.bg_chrome
                    })),
                    text_color: pal.text_primary,
                    border: Border { color: pal.border_subtle, width: 1.0, radius: 14.0.into() },
                    ..Default::default()
                })
                .on_press(UiMsg::ToggleCallMute),
                button(
                    row![
                        icons::icon(icons::PHONE_HANGUP, 14.0, Color::WHITE),
                        text("End").size(12).color(Color::WHITE),
                    ]
                    .align_y(Alignment::Center)
                    .spacing(5),
                )
                .padding([7, 12])
                .style(move |_t, _s| button::Style {
                    background: Some(Background::Color(pal.danger)),
                    text_color: Color::WHITE,
                    border: Border { radius: 14.0.into(), ..Default::default() },
                    ..Default::default()
                })
                .on_press(UiMsg::HangupCall),
            ]
            .align_y(Alignment::Center)
            .spacing(10),
            row![
                button(
                    row![
                        icons::icon(
                            if video_sending { icons::VIDEO_OFF } else { icons::VIDEO },
                            13.0,
                            if video_sending { pal.on_accent } else { pal.text_primary },
                        ),
                        text(if video_sending { "Stop Video" } else { "Video" })
                            .size(11)
                            .color(if video_sending { pal.on_accent } else { pal.text_primary }),
                    ]
                    .align_y(Alignment::Center)
                    .spacing(4),
                )
                .padding([4, 9])
                .style(move |_t, s| if video_sending { primary_btn(pal, s) } else { ghost_btn(pal, s) })
                .on_press(if video_sending {
                    UiMsg::StopCallVideo
                } else {
                    UiMsg::UpgradeCallToVideo
                }),
                button(text(if hand { "Lower hand" } else { "Raise hand" }).size(11).color(if hand { pal.on_accent } else { pal.text_primary }))
                    .padding([4, 9])
                    .style(move |_t, s| if hand { primary_btn(pal, s) } else { ghost_btn(pal, s) })
                    .on_press(UiMsg::ToggleCallHandRaised),
                button(
                    row![
                        icons::icon(icons::SCREEN_SHARE, 13.0, if sharing { pal.on_accent } else { pal.text_primary }),
                        text(if sharing { "Stop share" } else { "Screen share" })
                            .size(11)
                            .color(if sharing { pal.on_accent } else { pal.text_primary }),
                    ]
                    .align_y(Alignment::Center)
                    .spacing(4),
                )
                    .padding([4, 9])
                    .style(move |_t, s| if sharing { primary_btn(pal, s) } else { ghost_btn(pal, s) })
                    .on_press(UiMsg::ToggleCallScreenShare),
                if video_sending {
                    Element::from(
                        row![
                            button(
                                text(format!("Switch to {}", next_source.label()))
                                    .size(11)
                                    .color(pal.accent),
                            )
                            .padding([4, 9])
                            .style(move |_t, s| ghost_btn(pal, s))
                            .on_press(UiMsg::SwitchCallVideoSource(next_source)),
                            button(text("Rotate cam").size(11).color(pal.text_primary))
                                .padding([4, 8])
                                .style(move |_t, s| ghost_btn(pal, s))
                                .on_press(UiMsg::RotateCallVideoOrientation),
                        ]
                        .spacing(4),
                    )
                } else {
                    Element::from(
                        button(text("Re-req video").size(11).color(pal.text_muted))
                            .padding([4, 8])
                            .style(move |_t, s| ghost_btn(pal, s))
                            .on_press(UiMsg::ReRequestCallVideoUpgrade),
                    )
                },
                button(text(if approval { "Approval ON" } else { "Approval" }).size(11).color(if approval { pal.on_accent } else { pal.text_primary }))
                    .padding([4, 8])
                    .style(move |_t, s| if approval { primary_btn(pal, s) } else { ghost_btn(pal, s) })
                    .on_press(UiMsg::ToggleCallApprovalRequired),
                button(text("+ Invite").size(11).color(pal.accent))
                    .padding([4, 8])
                    .style(move |_t, s| ghost_btn(pal, s))
                    .on_press(UiMsg::InviteActiveChatToCall),
                button(text("Ring").size(11).color(pal.text_primary))
                    .padding([4, 8])
                    .style(move |_t, s| ghost_btn(pal, s))
                    .on_press(UiMsg::RingActiveChatInCall),
                horizontal_space(),
                button(emoji_sprites::render_emoji("👍", 16.0))
                    .padding([3, 6])
                    .style(move |_t, s| ghost_btn(pal, s))
                    .on_press(UiMsg::SendCallReaction("👍".to_string())),
                button(emoji_sprites::render_emoji("😂", 16.0))
                    .padding([3, 6])
                    .style(move |_t, s| ghost_btn(pal, s))
                    .on_press(UiMsg::SendCallReaction("😂".to_string())),
                button(emoji_sprites::render_emoji("❤️", 16.0))
                    .padding([3, 6])
                    .style(move |_t, s| ghost_btn(pal, s))
                    .on_press(UiMsg::SendCallReaction("❤️".to_string())),
                button(emoji_sprites::render_emoji("👏", 16.0))
                    .padding([3, 6])
                    .style(move |_t, s| ghost_btn(pal, s))
                    .on_press(UiMsg::SendCallReaction("👏".to_string())),
            ]
            .align_y(Alignment::Center)
            .spacing(6),
        ]
        .spacing(8);
        if call.video_upgrade_pending {
            hud_col = hud_col.push(
                row![
                    text("Peer requested video upgrade").size(12).color(pal.accent),
                    horizontal_space(),
                    button(text("Accept Video").size(11).color(pal.on_accent))
                        .padding([5, 10])
                        .style(move |_t, s| primary_btn(pal, s))
                        .on_press(UiMsg::AcceptCallVideoUpgrade),
                ]
                .align_y(Alignment::Center)
                .spacing(8),
            );
        }
        if let Some(cam_err) = call.camera_error.as_deref() {
            hud_col = hud_col.push(
                container(
                    row![
                        icons::icon(icons::VIDEO_OFF, 14.0, pal.danger),
                        text(cam_err).size(11).color(pal.text_primary),
                    ]
                    .align_y(Alignment::Center)
                    .spacing(8),
                )
                .width(Length::Fill)
                .padding([7, 10])
                .style(move |_| container::Style {
                    background: Some(Background::Color(pal.bg_card_inner)),
                    border: Border {
                        color: pal.danger,
                        width: 1.0,
                        radius: 8.0.into(),
                    },
                    ..Default::default()
                }),
            );
        }
        if remote_video_frame.is_some() || local_video_frame.is_some() {
            let main_stage: Element<'a, UiMsg> = if let Some(vhandle) = remote_video_frame {
                container(
                    image(vhandle.clone())
                        .content_fit(ContentFit::Contain)
                        .width(Length::Fill)
                        .height(Length::Fixed(300.0)),
                )
                .width(Length::Fill)
                .height(Length::Fixed(300.0))
                .clip(true)
                .style(move |_| container::Style {
                    background: Some(Background::Color(Color::from_rgb(0.04, 0.05, 0.06))),
                    border: Border {
                        color: if peer_speaking { pal.accent } else { pal.border_subtle },
                        width: if peer_speaking { 2.0 } else { 1.0 },
                        radius: 12.0.into(),
                    },
                    ..Default::default()
                })
                .into()
            } else {
                container(
                    column![
                        icons::icon(icons::VIDEO, 26.0, pal.text_muted),
                        text(format!("Waiting for {}'s video...", call.peer_name))
                            .size(12)
                            .color(pal.text_muted),
                    ]
                    .align_x(Alignment::Center)
                    .spacing(6),
                )
                .center_x(Length::Fill)
                .center_y(Length::Fixed(210.0))
                .style(move |_| container::Style {
                    background: Some(Background::Color(Color::from_rgb(0.04, 0.05, 0.06))),
                    border: Border { color: pal.border_subtle, width: 1.0, radius: 10.0.into() },
                    ..Default::default()
                })
                .into()
            };

            let stage_layered: Element<'a, UiMsg> = if let Some(lhandle) = local_video_frame {
                let pip_self = container(
                    stack![
                        image(lhandle.clone())
                            .content_fit(ContentFit::Cover)
                            .width(Length::Fixed(132.0))
                            .height(Length::Fixed(78.0)),
                        container(
                            text(format!("You ({})", call.video_source_mode.label()))
                                .size(9)
                                .color(Color::WHITE),
                        )
                        .padding([2, 5])
                        .style(|_| container::Style {
                            background: Some(Background::Color(Color::from_rgba(0.0, 0.0, 0.0, 0.58))),
                            border: Border { radius: 4.0.into(), ..Default::default() },
                            ..Default::default()
                        }),
                    ]
                    .width(Length::Fixed(132.0))
                    .height(Length::Fixed(78.0)),
                )
                .clip(true)
                .style(move |_| container::Style {
                    border: Border {
                        color: if local_speaking { pal.accent } else { Color::WHITE },
                        width: if local_speaking { 2.0 } else { 1.0 },
                        radius: 8.0.into(),
                    },
                    ..Default::default()
                });
                stack![
                    main_stage,
                    container(column![vertical_space(), row![horizontal_space(), pip_self]].padding(10))
                        .width(Length::Fill)
                        .height(Length::Fill),
                ]
                .width(Length::Fill)
                .into()
            } else {
                main_stage
            };
            hud_col = hud_col.push(stage_layered);
        }

        if call.is_group && !call.participants.is_empty() {
            let visible: Vec<&String> = call.participants.iter().take(9).collect();
            let cols_per_row = if visible.len() <= 2 {
                2
            } else if visible.len() <= 4 {
                2
            } else {
                3
            };
            let mut gallery_col = column![
                row![
                    text(format!("{} participants · E2EE", call.participants.len()))
                        .size(10)
                        .color(pal.text_muted),
                    horizontal_space(),
                    text(&call.codec_label).size(10).color(pal.accent),
                ]
                .align_y(Alignment::Center),
            ]
            .spacing(6);
            for chunk in visible.chunks(cols_per_row) {
                let mut grid = row![].spacing(6).align_y(Alignment::Center);
                for p in chunk {
                    let is_spk = call.active_speaker_jid.as_deref() == Some(p.as_str());
                    let label = formatting::format_jid_human(p);
                    let short: String = label.chars().take(14).collect();
                    grid = grid.push(
                        container(
                            column![
                                container(
                                    text(
                                        short
                                            .chars()
                                            .find(|c| c.is_alphanumeric())
                                            .unwrap_or('#')
                                            .to_ascii_uppercase()
                                            .to_string()
                                    )
                                    .size(13)
                                    .color(pal.on_accent),
                                )
                                .center_x(Length::Fixed(32.0))
                                .center_y(Length::Fixed(32.0))
                                .style(move |_| container::Style {
                                    background: Some(Background::Color(if is_spk {
                                        pal.accent
                                    } else {
                                        pal.bg_hover
                                    })),
                                    border: Border { radius: 16.0.into(), ..Default::default() },
                                    ..Default::default()
                                }),
                                text(if is_spk {
                                    format!("{short} · Speaking")
                                } else {
                                    short
                                })
                                .size(10)
                                .color(if is_spk { pal.accent } else { pal.text_primary }),
                            ]
                            .align_x(Alignment::Center)
                            .spacing(3),
                        )
                        .padding([8, 10])
                        .width(Length::Fill)
                        .style(move |_| container::Style {
                            background: Some(Background::Color(pal.bg_card_inner)),
                            border: Border {
                                color: if is_spk { pal.accent } else { pal.border_subtle },
                                width: if is_spk { 2.0 } else { 1.0 },
                                radius: 10.0.into(),
                            },
                            ..Default::default()
                        }),
                    );
                }
                gallery_col = gallery_col.push(grid);
            }
            hud_col = hud_col.push(gallery_col);
        }

        for w_user in &call.waiting_users {
            let u1 = w_user.clone();
            let u2 = w_user.clone();
            hud_col = hud_col.push(
                row![
                    text(format!("Waiting: {}", formatting::format_jid_human(w_user)))
                        .size(11)
                        .color(pal.text_muted)
                        .width(Length::Fill),
                    button(text("Admit").size(11).color(pal.accent))
                        .padding([3, 8])
                        .style(move |_t, s| ghost_btn(pal, s))
                        .on_press(UiMsg::AdmitCallWaitingUser(u1)),
                    button(text("Deny").size(11).color(pal.danger))
                        .padding([3, 8])
                        .style(move |_t, s| ghost_btn(pal, s))
                        .on_press(UiMsg::DenyCallWaitingUser(u2)),
                ]
                .align_y(Alignment::Center)
                .spacing(6),
            );
        }
        let card = container(hud_col)
            .width(Length::Fixed(540.0))
            .padding([12, 16])
            .style(move |_| popover_box(pal));
        return Some(
            container(column![row![horizontal_space(), card], vertical_space()].padding(18))
                .width(Length::Fill)
                .height(Length::Fill)
                .into(),
        );
    }
    None
}

/// Multi-Account Switcher popover anchored to the left navigation rail.
pub fn view_account_switcher_overlay<'a>(
    pal: Palette,
    registry: &'a AccountRegistry,
    new_account_draft: &'a str,
) -> Element<'a, UiMsg> {
    let mut list = column![
        text("WhatsApp Accounts").size(14).color(pal.text_primary),
        text("Switch between Personal and Business sessions inside one app.")
            .size(11)
            .color(pal.text_muted),
    ]
    .spacing(6);

    for acct in &registry.accounts {
        let is_active = acct.id == registry.active_id;
        let id_switch = acct.id.clone();
        let id_remove = acct.id.clone();
        let badge = if acct.is_business { "Business" } else { "Personal" };
        let mut r = row![
            container(text(if is_active { "●" } else { "○" }).size(12).color(if is_active {
                pal.accent
            } else {
                pal.text_muted
            }))
            .width(Length::Fixed(18.0)),
            column![
                text(&acct.label).size(13).color(pal.text_primary),
                text(if acct.phone_hint.is_empty() {
                    badge.to_string()
                } else {
                    format!("{badge} · {}", acct.phone_hint)
                })
                .size(11)
                .color(pal.text_muted),
            ]
            .spacing(1)
            .width(Length::Fill),
        ]
        .align_y(Alignment::Center)
        .spacing(6);

        if !is_active {
            r = r.push(
                button(text("Switch").size(11).color(pal.on_accent))
                    .padding([4, 10])
                    .style(move |_t, s| primary_btn(pal, s))
                    .on_press(UiMsg::SwitchAccount(id_switch)),
            );
        } else {
            r = r.push(text("Active").size(11).color(pal.accent));
        }
        if registry.accounts.len() > 1 {
            r = r.push(
                button(icons::icon(icons::TRASH, 13.0, pal.danger))
                    .padding(4)
                    .style(move |_t, s| ghost_btn(pal, s))
                    .on_press(UiMsg::RemoveAccount(id_remove)),
            );
        }
        list = list.push(
            container(r)
                .padding([7, 10])
                .width(Length::Fill)
                .style(move |_| container::Style {
                    background: Some(Background::Color(if is_active {
                        pal.accent_dim
                    } else {
                        pal.bg_card_inner
                    })),
                    border: Border {
                        color: if is_active { pal.accent } else { pal.border_subtle },
                        width: 1.0,
                        radius: 8.0.into(),
                    },
                    ..Default::default()
                }),
        );
    }

    list = list.push(divider(pal)).push(
        row![
            text_input("New account label (e.g. Store Support)", new_account_draft)
                .on_input(UiMsg::NewAccountDraftChanged)
                .on_submit(UiMsg::AddAccount)
                .padding(7)
                .size(12)
                .style(move |_t, s| input_style(pal, s)),
            button(text("+ Add").size(12).color(pal.on_accent))
                .padding([7, 12])
                .style(move |_t, s| primary_btn(pal, s))
                .on_press(UiMsg::AddAccount),
        ]
        .align_y(Alignment::Center)
        .spacing(8),
    );

    let card = container(list)
        .width(Length::Fixed(336.0))
        .padding(14)
        .style(move |_| popover_box(pal));

    container(column![vertical_space(), row![card, horizontal_space()]].padding(iced::Padding {
        top: 12.0,
        right: 12.0,
        bottom: 64.0,
        left: 72.0,
    }))
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

/// Full-screen WhatsApp-style Status Story Viewer with 60fps segmented progress bar, pause/play,
/// prev/next navigation, quick emoji reactions, and reply input.
#[allow(clippy::too_many_arguments)]
pub fn view_status_story_overlay<'a>(
    pal: Palette,
    items: &'a [StatusUpdateItem],
    active_idx: usize,
    progress: f32,
    paused: bool,
    reply_draft: &'a str,
    media_handles: &'a std::collections::HashMap<std::path::PathBuf, image::Handle>,
    story_video_frame: Option<&'a image::Handle>,
) -> Element<'a, UiMsg> {
    let Some(item) = items.get(active_idx) else {
        return container(text("")).into();
    };
    let mut segs = row![].spacing(4).width(Length::Fill);
    for i in 0..items.len() {
        let fill_frac = if i < active_idx {
            1.0
        } else if i == active_idx {
            progress.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let bar = container(
            container(text(""))
                .width(Length::FillPortion(((fill_frac * 100.0).round() as u16).max(1)))
                .height(Length::Fixed(3.0))
                .style(move |_| container::Style {
                    background: Some(Background::Color(if fill_frac > 0.0 {
                        Color::WHITE
                    } else {
                        Color::TRANSPARENT
                    })),
                    border: Border { radius: 2.0.into(), ..Default::default() },
                    ..Default::default()
                }),
        )
        .width(Length::Fill)
        .height(Length::Fixed(3.0))
        .style(|_| container::Style {
            background: Some(Background::Color(Color::from_rgba(1.0, 1.0, 1.0, 0.28))),
            border: Border { radius: 2.0.into(), ..Default::default() },
            ..Default::default()
        });
        segs = segs.push(bar);
    }

    let top_bar = column![
        segs,
        row![
            text(&item.sender_name).size(15).color(Color::WHITE),
            text(formatting::format_chat_list_time(item.ts))
                .size(12)
                .color(Color::from_rgba(1.0, 1.0, 1.0, 0.7)),
            horizontal_space(),
            button(text(if paused { "Resume" } else { "Pause" }).size(12).color(Color::WHITE))
                .padding([5, 10])
                .style(move |_t, s| ghost_btn(pal, s))
                .on_press(UiMsg::ToggleStoryPause),
            button(icons::icon(icons::CLOSE, 18.0, Color::WHITE))
                .padding(6)
                .style(move |_t, s| ghost_btn(pal, s))
                .on_press(UiMsg::CloseStoryViewer),
        ]
        .align_y(Alignment::Center)
        .spacing(10),
    ]
    .spacing(10)
    .max_width(540.0);

    let center_content: Element<'a, UiMsg> = if let Some(h) = story_video_frame.cloned().or_else(|| {
        item.media
            .as_ref()
            .and_then(|a| a.preview_path())
            .and_then(|p| media_handles.get(p))
            .cloned()
    })
    {
        column![
            image(h)
                .content_fit(ContentFit::Contain)
                .width(Length::Fill)
                .height(Length::Fill),
            if !item.body.trim().is_empty() {
                Element::from(text(&item.body).size(15).color(Color::WHITE))
            } else {
                Element::from(text(""))
            },
        ]
        .align_x(Alignment::Center)
        .spacing(10)
        .into()
    } else {
        let story_bg = item
            .background_argb
            .map(|argb| {
                let r = ((argb >> 16) & 0xff) as u8;
                let g = ((argb >> 8) & 0xff) as u8;
                let b = (argb & 0xff) as u8;
                Color::from_rgb8(r, g, b)
            })
            .unwrap_or(pal.accent_dim);
        container(
            text(&item.body)
                .size(26)
                .shaping(text::Shaping::Advanced)
                .color(Color::WHITE),
        )
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .padding(32)
        .max_width(520.0)
        .style(move |_| container::Style {
            background: Some(Background::Color(story_bg)),
            border: Border { radius: 16.0.into(), ..Default::default() },
            ..Default::default()
        })
        .into()
    };

    let story_emojis = ["😍", "😂", "😮", "😢", "🙏", "👏", "🎉", "💯"];
    emoji_sprites::warm_batch(story_emojis);
    let quick_rx = row(story_emojis.into_iter().map(|e| {
        let sender = item.sender_jid.clone();
        let body = item.body.clone();
        let emoji = e.to_string();
        button(emoji_sprites::render_emoji(e, 24.0))
            .padding([4, 7])
            .style(move |_t, s| ghost_btn(pal, s))
            .on_press(UiMsg::QuickReactStatus(sender, body, emoji))
            .into()
    }))
    .spacing(6);

    let reply_bar = container(
        row![
            text_input("Reply to status...", reply_draft)
                .on_input(UiMsg::StatusReplyDraftChanged)
                .on_submit(UiMsg::SendStatusReply)
                .padding(9)
                .style(move |_t, s| input_style(pal, s)),
            button(text("Send").size(12).color(pal.on_accent))
                .padding([9, 16])
                .style(move |_t, s| primary_btn(pal, s))
                .on_press(UiMsg::SendStatusReply),
        ]
        .align_y(Alignment::Center)
        .spacing(8),
    )
    .max_width(520.0);

    container(
        column![
            container(top_bar).center_x(Length::Fill),
            row![
                button(icons::icon(icons::CHEVRON_LEFT, 26.0, Color::WHITE))
                    .padding(14)
                    .style(move |_t, s| ghost_btn(pal, s))
                    .on_press(UiMsg::StepStory(-1)),
                container(center_content)
                    .center_x(Length::Fill)
                    .center_y(Length::Fill)
                    .width(Length::Fill)
                    .height(Length::Fill),
                button(icons::icon(icons::CHEVRON_RIGHT, 26.0, Color::WHITE))
                    .padding(14)
                    .style(move |_t, s| ghost_btn(pal, s))
                    .on_press(UiMsg::StepStory(1)),
            ]
            .align_y(Alignment::Center)
            .height(Length::Fill),
            container(column![quick_rx, reply_bar].align_x(Alignment::Center).spacing(10))
                .center_x(Length::Fill),
        ]
        .spacing(14)
        .padding(20),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .style(|_| container::Style {
        background: Some(Background::Color(Color::from_rgba(0.04, 0.05, 0.06, 0.96))),
        ..Default::default()
    })
    .into()
}
/// Standalone extension-style Privacy Blur control popover (kept separate from main Settings).
pub fn view_privacy_blur_popover<'a>(
    pal: Palette,
    cfg: PrivacyBlurConfig,
) -> Element<'a, UiMsg> {
    let status_pill = container(
        text(if cfg.enabled { "ACTIVE" } else { "OFF" })
            .size(10)
            .color(if cfg.enabled { pal.on_accent } else { pal.text_muted }),
    )
    .padding([3, 8])
    .style(move |_| container::Style {
        background: Some(Background::Color(if cfg.enabled {
            pal.accent
        } else {
            pal.bg_chrome
        })),
        border: Border {
            radius: 10.0.into(),
            ..Default::default()
        },
        ..Default::default()
    });

    let blur_toggle = |title: &'static str, desc: &'static str, active: bool, field: PrivacyBlurField| -> Element<'a, UiMsg> {
        let knob_bg = if active { pal.accent } else { pal.bg_chrome };
        let knob_border = if active { pal.accent } else { pal.border_subtle };
        let track = container(
            row![
                if active { horizontal_space().into() } else { Element::from(text("")) },
                container(text(""))
                    .width(Length::Fixed(14.0))
                    .height(Length::Fixed(14.0))
                    .style(move |_| container::Style {
                        background: Some(Background::Color(if active { pal.on_accent } else { pal.text_muted })),
                        border: Border { radius: 7.0.into(), ..Default::default() },
                        ..Default::default()
                    }),
                if !active { horizontal_space().into() } else { Element::from(text("")) },
            ]
            .align_y(Alignment::Center),
        )
        .width(Length::Fixed(34.0))
        .height(Length::Fixed(18.0))
        .padding([2, 2])
        .style(move |_| container::Style {
            background: Some(Background::Color(knob_bg)),
            border: Border {
                color: knob_border,
                width: 1.0,
                radius: 9.0.into(),
            },
            ..Default::default()
        });

        button(
            row![
                column![
                    text(title).size(13).color(pal.text_primary),
                    text(desc).size(11).color(pal.text_muted),
                ]
                .spacing(2)
                .width(Length::Fill),
                track,
            ]
            .align_y(Alignment::Center)
            .spacing(10),
        )
        .width(Length::Fill)
        .padding([7, 8])
        .style(move |_t, s| button::Style {
            background: Some(Background::Color(if matches!(s, button::Status::Hovered) {
                pal.bg_hover
            } else {
                Color::TRANSPARENT
            })),
            text_color: pal.text_primary,
            border: Border { radius: 8.0.into(), ..Default::default() },
            ..Default::default()
        })
        .on_press(UiMsg::TogglePrivacyBlurField(field))
        .into()
    };

    let strength_row = row(BlurStrength::ALL.into_iter().map(|st| {
        let selected = cfg.strength == st;
        button(
            text(st.label())
                .size(11)
                .color(if selected { pal.on_accent } else { pal.text_primary }),
        )
        .padding([5, 11])
        .style(move |_t, s| button::Style {
            background: Some(Background::Color(if selected {
                pal.accent
            } else if matches!(s, button::Status::Hovered) {
                pal.bg_hover
            } else {
                pal.bg_chrome
            })),
            text_color: if selected { pal.on_accent } else { pal.text_primary },
            border: Border {
                color: if selected { pal.accent } else { pal.border_subtle },
                width: 1.0,
                radius: 10.0.into(),
            },
            ..Default::default()
        })
        .on_press(UiMsg::SetPrivacyBlurStrength(st))
        .into()
    }))
    .spacing(6);

    let body = column![
        row![
            icons::icon(if cfg.enabled { icons::EYE_OFF } else { icons::EYE }, 18.0, pal.accent),
            column![
                text("Privacy Blur").size(15).color(pal.text_primary),
                text("Hover any block to reveal · Ctrl+Shift+B")
                    .size(10)
                    .color(pal.text_muted),
            ]
            .spacing(1)
            .width(Length::Fill),
            status_pill,
        ]
        .align_y(Alignment::Center)
        .spacing(10),
        divider(pal),
        blur_toggle(
            "Enable Privacy Blur",
            "Master switch for hover-to-reveal masking",
            cfg.enabled,
            PrivacyBlurField::Master,
        ),
        divider(pal),
        blur_toggle(
            "All messages in chat",
            "Hover a bubble to unblur only that bubble",
            cfg.blur_messages,
            PrivacyBlurField::Messages,
        ),
        blur_toggle(
            "Recent message previews",
            "Mask last-message snippets in chat list",
            cfg.blur_previews,
            PrivacyBlurField::Previews,
        ),
        blur_toggle(
            "Names & profile avatars",
            "Mask contact names & photos until hovered",
            cfg.blur_contacts,
            PrivacyBlurField::Contacts,
        ),
        blur_toggle(
            "Media, stickers & GIFs",
            "Mask inline photos & videos until hovered",
            cfg.blur_media,
            PrivacyBlurField::Media,
        ),
        blur_toggle(
            "Message text input",
            "Mask draft composer until cursor enters",
            cfg.blur_composer,
            PrivacyBlurField::Composer,
        ),
        divider(pal),
        row![
            text("Veil strength").size(12).color(pal.text_muted),
            horizontal_space(),
            strength_row,
        ]
        .align_y(Alignment::Center)
        .padding([2, 6]),
        row![
            button(text("Blur all").size(11).color(pal.on_accent))
                .width(Length::Fill)
                .padding([7, 10])
                .style(move |_t, _s| button::Style {
                    background: Some(Background::Color(pal.accent)),
                    text_color: pal.on_accent,
                    border: Border { radius: 8.0.into(), ..Default::default() },
                    ..Default::default()
                })
                .on_press(UiMsg::SetPrivacyBlurAll(true)),
            button(text("Disable all").size(11).color(pal.text_primary))
                .width(Length::Fill)
                .padding([7, 10])
                .style(move |_t, s| button::Style {
                    background: Some(Background::Color(if matches!(s, button::Status::Hovered) {
                        pal.bg_hover
                    } else {
                        pal.bg_chrome
                    })),
                    text_color: pal.text_primary,
                    border: Border { color: pal.border_subtle, width: 1.0, radius: 8.0.into() },
                    ..Default::default()
                })
                .on_press(UiMsg::SetPrivacyBlurAll(false)),
        ]
        .spacing(8),
    ]
    .spacing(6)
    .padding(14);

    let card = container(body)
        .width(Length::Fixed(312.0))
        .style(move |_| popover_box(pal));

    container(
        column![
            vertical_space(),
            row![horizontal_space().width(Length::Fixed(72.0)), card],
        ]
        .padding(iced::Padding {
            top: 12.0,
            right: 12.0,
            bottom: 68.0,
            left: 0.0,
        }),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}
