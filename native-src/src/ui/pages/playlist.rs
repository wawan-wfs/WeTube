use crate::api::innertube;
use crate::api::types::*;
use crate::player::controller::player;
use crate::store;
use crate::ui::app::{Route, confirm, navigate, prompt_text};
use crate::ui::cards::*;
use crate::ui::widgets::*;
use crate::ui::*;

enum Source {
    Remote(String),
    Local(i64),
}

pub struct PlaylistPage {
    source: Source,
    title: String,
    owner: Option<(String, Option<String>)>,
    count_text: Option<String>,
    description: Option<String>,
    videos: Load<Vec<VideoItem>>,
    continuation: Option<String>,
    loading_more: bool,
    scroll: ScrollHandle,
    protected: bool,
    info: Option<PlaylistItem>,
    /// loaded through the signed-in account (continuations go there too)
    authed: bool,
    filter: Option<Entity<gpui_kit::component::input::InputState>>,
    /// 0 playlist order, 1 title, 2 longest, 3 shortest, 4 channel
    sort: u8,
    catalog:crate::wetube_catalog::Catalog,
    collection_tools:bool,
}

impl PlaylistPage {
    pub fn remote(id: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut s = Self::base(Source::Remote(id.clone()));
        s.make_filter(window, cx);
        cx.spawn(async move |this, cx| {
            let res = blocking(move || {
                let own = matches!(id.as_str(), "WL" | "LL") || id.starts_with("LL");
                let signed = crate::api::auth::signed_in();
                if own && signed {
                    return crate::api::auth::playlist(&id).map(|p| (p, true));
                }
                match innertube::playlist(&id) {
                    Ok(p) if !p.videos.is_empty() || !signed => Ok((p, false)),
                    // private / unlisted: only the owner's account can see it
                    other => crate::api::auth::playlist(&id).map(|p| (p, true)).or_else(|e| other.map(|p| (p, false)).map_err(|_| e)),
                }
            })
            .await;
            let _ = this.update(cx, |this, cx| {
                match res {
                    Ok((p, authed)) => {
                        this.authed = authed;
                        this.title = p.info.title.clone();
                        this.owner = p.info.channel_name.clone().map(|n| (n, p.info.channel_id.clone()));
                        this.count_text = p.info.video_count_text.clone();
                        this.description = p.description.clone();
                        this.videos = Load::Ready(p.videos);
                        this.continuation = p.continuation;
                        this.info = Some(p.info);
                    }
                    Err(e) => this.videos = Load::Error(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
        s.title = "Playlist".into();
        s
    }

    pub fn local(id: i64, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut s = Self::base(Source::Local(id));
        s.make_filter(window, cx);
        s.reload_local();
        s
    }

    fn make_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let f = cx.new(|cx| gpui_kit::component::input::InputState::new(window, cx).placeholder("Search in playlist"));
        cx.observe(&f, |_, _, cx| cx.notify()).detach();
        self.filter = Some(f);
    }

    /// Videos after the search filter and sort, with their index in the playlist.
    fn visible(&self, cx: &App) -> Vec<usize> {
        let q=self.filter.as_ref().map(|f|f.read(cx).value().trim().to_lowercase()).unwrap_or_default();
        let Some(videos)=self.videos.ready()else{return Vec::new();};
        let mut indices:Vec<usize>=videos.iter().enumerate()
            .filter(|(_,v)|q.is_empty()||v.title.to_lowercase().contains(&q)||v.channel_name.to_lowercase().contains(&q))
            .map(|(i,_)|i).collect();
        match self.sort {
            1=>indices.sort_by_cached_key(|&i|videos[i].title.to_lowercase()),
            2=>indices.sort_by_key(|&i|std::cmp::Reverse(videos[i].duration_secs.unwrap_or(0))),
            3=>indices.sort_by_key(|&i|videos[i].duration_secs.unwrap_or(u64::MAX)),
            4=>indices.sort_by_cached_key(|&i|videos[i].channel_name.to_lowercase()),
            _=>{}
        }
        indices
    }

    fn base(source: Source) -> Self {
        Self {
            source,
            title: String::new(),
            owner: None,
            count_text: None,
            description: None,
            videos: Load::Loading,
            continuation: None,
            loading_more: false,
            scroll: ScrollHandle::new(),
            protected: false,
            info: None,
            authed: false,
            filter: None,
            sort: 0,
            catalog:Default::default(),
            collection_tools:false,
        }
    }

    fn reload_local(&mut self) {
        if let Source::Local(id) = self.source {
            let pl = store::playlists().into_iter().find(|p| p.id == id);
            self.title = pl.as_ref().map(|p| p.name.clone()).unwrap_or_else(|| "Playlist".into());
            self.protected = pl.as_ref().map(|p| p.protected).unwrap_or(false);
            let items = store::playlist_items(id);
            self.count_text = Some(format!("{} videos", items.len()));
            self.owner = Some(("You".into(), None));
            self.videos = Load::Ready(items);
        }
    }

    fn load_more(&mut self, cx: &mut Context<Self>) {
        let Some(tok) = self.continuation.clone() else {
            self.loading_more = false;
            return;
        };
        let authed = self.authed;
        cx.spawn(async move |this, cx| {
            let res = blocking(move || if authed { crate::api::auth::browse_continue(&tok) } else { innertube::browse_continue(&tok) }).await;
            let _ = this.update(cx, |this, cx| {
                this.loading_more = false;
                match res {
                    Ok(p) => {
                        if let Some(v) = this.videos.ready_mut() {
                            v.extend(p.items.into_iter().filter_map(|i| match i {
                                Item::Video(v) => Some(v),
                                _ => None,
                            }));
                        }
                        this.continuation = p.continuation;
                    }
                    Err(_) => this.continuation = None,
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn playlist_param(&self) -> String {
        match &self.source {
            Source::Remote(id) => id.clone(),
            Source::Local(id) => format!("local:{id}"),
        }
    }

    fn play(&self, shuffle: bool, start_idx: usize, window: &mut Window, cx: &mut App) {
        let Some(videos) = self.videos.ready().cloned() else { return };
        if videos.is_empty() {
            return;
        }
        let mut q = videos;
        let mut idx = start_idx;
        if shuffle {
            use rand::seq::SliceRandom;
            q.shuffle(&mut rand::rng());
            idx = 0;
        }
        let first = q[idx].id.clone();
        player(cx).update(cx, |p, _| {
            p.queue = crate::wetube_occurrence::Queue::from_videos(q);
            p.queue_pos = Some(idx);
        });
        let list = if shuffle { None } else { Some(self.playlist_param()) };
        navigate(Route::Watch { id: first, playlist: list, start: None }, window, cx);
    }
}

impl Render for PlaylistPage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = pal(cx);
        let has_more = self.continuation.is_some();
        maybe_load_more(&self.scroll, &mut self.loading_more, has_more, cx, |this, cx| this.load_more(cx));
        let videos = self.videos.ready().map(Vec::as_slice).unwrap_or(&[]);
        let thumb = videos.first().map(|v| v.thumbnail.clone());
        let local_id = if let Source::Local(id) = self.source { Some(id) } else { None };
        let remote_info = self.info.clone();
        let saved = remote_info.as_ref().map(|i| store::is_playlist_saved(&i.id)).unwrap_or(false);
        let owner = self.owner.clone();
        let layout=workspace_surface(crate::wetube_workspace::Workspace::Playlist,cx);
        let compact=layout.compact;
        let compact_width=px(layout.rail_width);
        let header = div()
            .flex()
            .flex_col()
            .flex_none()
            .gap_4()
            .w(if compact { compact_width } else { px(360.) })
            .when(compact,|d|d.p_3()).when(!compact,|d|d.p_6())
            .rounded_2xl().border_1().border_color(p.border)
            .bg(linear_gradient(180., linear_color_stop(p.hover, 0.), linear_color_stop(p.bg, 1.)))
            .child(
                div()
                    .w_full()
                    .h(if compact{(compact_width*0.36).max(px(96.)).min(px(220.))}else{px(176.)})
                    .rounded_xl()
                    .overflow_hidden()
                    .bg(p.surface)
                    .when_some(thumb, |d, t| d.child(img(SharedString::from(t)).size_full().object_fit(ObjectFit::Cover))),
            )
            .child(div().text_2xl().font_weight(FontWeight::BOLD).text_color(p.text).child(self.title.clone()))
            .when_some(owner, |d, (name, cid)| {
                d.child(
                    div()
                        .id("pl-owner")
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.text)
                        .cursor_pointer()
                        .child(name)
                        .on_click(move |_, window, cx| {
                            if let Some(c) = cid.clone() {
                                navigate(Route::Channel(c), window, cx)
                            }
                        }),
                )
            })
            .child({
                let total: u64 = videos.iter().filter_map(|v| v.duration_secs).sum();
                let count = self.count_text.clone().unwrap_or_else(|| format!("{} videos", videos.len()));
                let dur = if total >= 3600 { format!("{} h {} min", total / 3600, (total % 3600) / 60) } else if total > 0 { format!("{} min", total / 60) } else { String::new() };
                div().flex().gap_2().text_xs().text_color(p.text2).child(count).when(!dur.is_empty(), |d| d.child("•").child(dur))
            })
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(icon_button("pl-dl", "download", cx).bg(p.chip).on_click(cx.listener(|this, _, _, cx| {
                        let vids = this.videos.ready().cloned().unwrap_or_default();
                        crate::downloads::start_many(vids, cx);
                    })))
                    .child(icon_button("pl-share", "share-2", cx).bg(p.chip).on_click(cx.listener(|this, _, _, cx| {
                        match &this.source {
                            Source::Remote(id)=>copy_to_clipboard(format!("https://www.youtube.com/playlist?list={id}"),cx),
                            Source::Local(id)=>match store::playlist_link_list(*id){Ok(links)=>copy_to_clipboard(links,cx),Err(e)=>toast(cx,format!("Copy links failed: {e}"))},
                        }
                    })))
                    .when_some(remote_info, |d, info| {
                        d.child(
                            icon_button("pl-save", if saved { "bookmark-check" } else { "bookmark-plus" }, cx).bg(p.chip).on_click(move |_, _, cx| {
                                store::save_playlist(&info, !saved);
                                toast(cx, if saved { "Removed from library" } else { "Saved to library" });
                                cx.refresh_windows();
                            }),
                        )
                    })
                    .when_some(local_id.filter(|_| !self.protected), |d, id| {
                        d.child(icon_button("pl-rename", "pencil", cx).bg(p.chip).on_click(cx.listener(move |_, _, window, cx| {
                            prompt_text("Rename playlist", "Name", window, cx, move |name, _, cx| {
                                store::playlist_rename(id, &name);
                                cx.refresh_windows();
                            });
                        })))
                        .child(icon_button("pl-del", "trash-2", cx).bg(p.chip).on_click(move |_, window, cx| {
                            confirm("Delete playlist?", "This cannot be undone.", "Delete", window, cx, move |window, cx| {
                                store::playlist_delete(id);
                                navigate(Route::Library, window, cx);
                            });
                        }))
                    }),
            )
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        pill("pl-play", Some("play"), "Play all", cx)
                            .flex_1()
                            .justify_center()
                            .bg(p.chip_active_bg)
                            .text_color(p.chip_active_fg)
                            .on_click(cx.listener(|this, _, window, cx| this.play(false, 0, window, cx))),
                    )
                    .child(pill("pl-shuffle", Some("shuffle"), "Shuffle", cx).flex_1().justify_center().on_click(cx.listener(|this, _, window, cx| this.play(true, 0, window, cx)))),
            )
            .when(local_id.is_some(),|d|d.child(pill("pl-tools-toggle",Some(if self.collection_tools{"chevron-up"}else{"chevron-down"}),if self.collection_tools{"Hide collection tools"}else{"Collection tools"},cx).on_click(cx.listener(|this,_,_,cx|{this.collection_tools^=true;cx.notify();}))))
            .when_some(local_id.filter(|_|self.collection_tools),|d,id|d.child(pill("pl-import-links",Some("upload"),"Append video links",cx).on_click(cx.listener(move|_,_,_,cx|{
                let rx=cx.prompt_for_paths(PathPromptOptions{files:true,directories:false,multiple:false,prompt:Some("Append video links".into())});
                cx.spawn(async move|this,cx|{
                    if let Ok(Ok(Some(paths)))=rx.await{if let Some(path)=paths.into_iter().next(){
                        let result=blocking(move||store::import_link_collection(&path,Some(id))).await;
                        let _=this.update(cx,|this,cx|{match result{Ok(r)=>{this.reload_local();toast(cx,format!("Added {} videos; {} duplicates skipped",r.added,r.duplicates));},Err(e)=>toast(cx,format!("Import failed: {e}"))}cx.notify();});
                    }}
                }).detach();
            }))))
            .when_some(local_id.filter(|_|self.collection_tools),|d,id|d.child(div().flex().flex_wrap().gap_2()
                .child(pill("pl-copy-links",Some("copy"),"Copy all links",cx).on_click(move|_,_,cx|match store::playlist_link_list(id){Ok(links)=>copy_to_clipboard(links,cx),Err(e)=>toast(cx,format!("Copy links failed: {e}"))}))
                .child(pill("pl-duplicate",Some("copy"),"Duplicate playlist",cx).on_click(move|_,_,cx|{
                    cx.spawn(async move|cx|{let result=blocking(move||store::duplicate_local_playlist(id)).await;
                        let _=cx.update(|cx|{match result{Ok(r)=>toast(cx,format!("Duplicated {} videos to a new local playlist",r.added)),Err(e)=>toast(cx,format!("Duplicate failed: {e}"))}cx.refresh_windows();});}).detach();
                }))))
            .when_some(local_id.filter(|_|self.collection_tools),|d,id|d.child(div().flex().flex_col().gap_2().p_3().rounded_lg().bg(p.surface2)
                .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(p.text).child("Collection tools"))
                .child(pill("pl-export-archive",Some("download"),"Export this playlist",cx).on_click(move|_,_,cx|crate::ui::pages::library::export_collection_archive(Some(id),cx)))
                .child(pill("pl-hydrate-local",Some("refresh-cw"),"Fill titles from local history",cx).on_click(cx.listener(move|_,_,_,cx|{
                    cx.spawn(async move|this,cx|{let result=blocking(move||store::hydrate_local_playlist(id)).await;
                        let _=this.update(cx,|this,cx|{match result{Ok(n)=>{this.reload_local();toast(cx,format!("Updated {n} placeholder videos from local history"));},Err(e)=>toast(cx,format!("Metadata update failed: {e}"))}cx.notify();});
                    }).detach();
                })))
                .child(div().text_xs().text_color(p.text2).child("Only missing titles are updated; no provider requests."))))
            .when_some(self.description.clone().filter(|d| !d.is_empty()), |d, desc| d.child(div().text_xs().text_color(p.text2).child(desc)));

        let list: AnyElement = match &self.videos {
            Load::Loading => spinner(cx).into_any_element(),
            Load::Error(e) => error_state(e, cx).into_any_element(),
            Load::Ready(v) if v.is_empty() => empty_state("list-video", "No videos in this playlist yet", "", cx).into_any_element(),
            Load::Ready(_) => {
                let query=self.filter.as_ref().map(|f|f.read(cx).value().trim().to_lowercase()).unwrap_or_default();
                self.catalog.context(&query);
                let shown=self.visible(cx);
                let page=self.catalog.window(shown.len(),60);
                let sort = self.sort;
                let mut bar = div().flex().flex_wrap().items_center().gap_2().pb_3().mb_1().border_b_1().border_color(p.border)
                    .child(div().text_xs().text_color(p.text2).child(format!("{} matching videos", shown.len())));
                if let Some(f) = &self.filter {
                    bar = bar.child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .w(px(260.))
                            .px_3()
                            .h_8()
                            .rounded_full()
                            .bg(p.chip)
                            .child(icon("search").size_4().text_color(p.text2))
                            .child(div().flex_1().child(gpui_kit::component::input::Input::new(f).appearance(false).cleanable(true))),
                    );
                }
                for (k, label) in [(0u8, "Default"), (1, "Title"), (2, "Longest"), (3, "Shortest"), (4, "Channel")] {
                    bar = bar.child(chip(SharedString::from(format!("pl-sort-{k}")), label, sort == k, cx).on_click(cx.listener(move |this, _, _, cx| {
                        this.sort = k;this.catalog.reset();
                        cx.notify();
                    })));
                }
                let mut col = div().flex().flex_col().gap_1().flex_1().min_w_0().child(bar);
                if shown.is_empty() {
                    col = col.child(div().py_8().text_sm().text_color(p.text2).child("No videos match"));
                }
                // Only clone visible metadata; indices still refer to the actual playlist order.
                let visible:Vec<_>=shown[page.range()].iter().filter_map(|&i|self.videos.ready()?.get(i).map(|v|(i,v.clone()))).collect();
                for (i, v) in visible.iter().map(|(i,v)|(*i,v)) {
                    let vid = v.id.clone();
                    let row = div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(div().w_6().text_sm().text_color(p.text2).text_center().child((i + 1).to_string()))
                        .child(div().flex_1().min_w_0().child(compact_row(
                            v,
                            false,
                            Some({
                                let entity = cx.entity().downgrade();
                                Arc::new(move |window: &mut Window, cx: &mut App| {
                                    if let Some(e) = entity.upgrade() {
                                        let page = e.read(cx);
                                        // play from this index keeping the playlist as queue
                                        let videos = page.videos.ready().cloned().unwrap_or_default();
                                        if !videos.get(i).is_some_and(|v|v.id==vid){toast(cx,"Playlist changed; select the video again");return;}
                                        let param = page.playlist_param();
                                        player(cx).update(cx, |p, _| {
                                            p.queue = crate::wetube_occurrence::Queue::from_videos(videos);
                                            p.queue_pos = Some(i);
                                        });
                                        let id = vid.clone();
                                        navigate(Route::Watch { id, playlist: Some(param), start: None }, window, cx);
                                    }
                                })
                            }),
                            cx,
                        )))
                        .when_some(local_id, |d, lid| {
                            let (a, b, c) = (v.id.clone(), v.id.clone(), v.id.clone());
                            d.child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .child(icon_button(SharedString::from(format!("up-{i}")), "chevron-up", cx).size_7().on_click(cx.listener(move |this, _, _, cx| {
                                        if !store::playlist_move(lid, &a, -1) { toast(cx, "Cannot move this item further"); }
                                        this.reload_local();
                                        cx.notify();
                                    })))
                                    .child(icon_button(SharedString::from(format!("dn-{i}")), "chevron-down", cx).size_7().on_click(cx.listener(move |this, _, _, cx| {
                                        if !store::playlist_move(lid, &b, 1) { toast(cx, "Cannot move this item further"); }
                                        this.reload_local();
                                        cx.notify();
                                    }))),
                            )
                            .child(icon_button(SharedString::from(format!("rm-{i}")), "trash-2", cx).on_click(cx.listener(move |this, _, _, cx| {
                                store::playlist_remove(lid, &c);
                                this.reload_local();
                                cx.notify();
                            })))
                        });
                    col = col.child(row);
                }
                col=col.child(catalog_nav("playlist-catalog",page,cx,|this,n|{this.catalog.page=n;this.scroll=ScrollHandle::new();}));
                if self.loading_more {
                    col = col.child(spinner(cx));
                }
                col.into_any_element()
            }
        };
        page_scroll("pl-scroll", &self.scroll).child(div().flex().flex_col().gap_4().px_6().pt_6().pb_24().child(div().flex().items_start().gap_6().when(compact, |d| d.flex_col()).child(header).child(list)))
    }
}
