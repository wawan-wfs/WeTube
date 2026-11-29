use crate::store;
use crate::ui::app::{Route, confirm, navigate, prompt_text};
use crate::ui::cards::*;
use crate::ui::widgets::*;
use crate::ui::*;
use gpui_kit::component::input::{Input, InputState};

/// A user-selected text file is imported offline into a local collection.
pub fn import_links(cx:&mut App){
    let rx=cx.prompt_for_paths(PathPromptOptions{files:true,directories:false,multiple:false,prompt:Some("Import video links".into())});
    cx.spawn(async move|cx|{
        if let Ok(Ok(Some(paths)))=rx.await{if let Some(path)=paths.into_iter().next(){
            let result=blocking(move||store::import_link_collection(&path,None)).await;
            let _=cx.update(|cx|{match result{Ok(r)=>toast(cx,format!("Created playlist: {} videos, {} duplicates skipped",r.added,r.duplicates)),Err(e)=>toast(cx,format!("Import failed: {e}"))}cx.refresh_windows();});
        }}
    }).detach();
}

/// Export a single local playlist or the full local collection to a new file.
pub fn export_collection_archive(only:Option<i64>,cx:&mut App){
    let dir=dirs::document_dir().unwrap_or_else(std::env::temp_dir);
    let rx=cx.prompt_for_new_path(&dir,Some("wetube-playlists.json"));
    cx.spawn(async move|cx|{
        if let Ok(Ok(Some(path)))=rx.await{
            let result=blocking(move||store::export_local_collections(&path,only)).await;
            let _=cx.update(|cx|match result{Ok(r)=>toast(cx,format!("Archived {} playlists · {} videos",r.playlists,r.videos)),Err(e)=>toast(cx,format!("Archive failed: {e}"))});
        }
    }).detach();
}
/// Validate an archive without creating collections or contacting a provider.
pub fn inspect_collection_archive(cx:&mut App){
    let rx=cx.prompt_for_paths(PathPromptOptions{files:true,directories:false,multiple:false,prompt:Some("Inspect playlist archive".into())});
    cx.spawn(async move|cx|{
        if let Ok(Ok(Some(paths)))=rx.await{if let Some(path)=paths.into_iter().next(){
            let result=blocking(move||{let bytes=crate::wetube_collection_archive::read(&path)?;crate::wetube_collection_archive::inspect(&bytes)}).await;
            let _=cx.update(|cx|match result{Ok(r)=>toast(cx,format!("Archive valid: {} playlists · {} videos. Nothing imported.",r.playlists,r.videos)),Err(e)=>toast(cx,format!("Archive validation failed: {e}"))});
        }}
    }).detach();
}
/// Explicit restore makes copies and never changes the existing collection.
pub fn restore_collection_archive(window:&mut Window,cx:&mut App){
    confirm("Restore playlist archive?","Choose a WeTube playlist archive to create new local playlists. Existing collections and account settings stay unchanged. The archive contains private viewing interests; keep it somewhere safe.","Choose archive",window,cx,|_,cx|{
        let rx=cx.prompt_for_paths(PathPromptOptions{files:true,directories:false,multiple:false,prompt:Some("Restore playlist archive".into())});
        cx.spawn(async move|cx|{
            if let Ok(Ok(Some(paths)))=rx.await{if let Some(path)=paths.into_iter().next(){
                let result=blocking(move||{let bytes=crate::wetube_collection_archive::read(&path)?;store::restore_local_collections(&bytes)}).await;
                let _=cx.update(|cx|{match result{Ok(r)=>toast(cx,format!("Restored {} local playlists · {} videos",r.playlists,r.videos)),Err(e)=>toast(cx,format!("Restore failed: {e}"))}crate::ui::app::refresh_all_pages(cx);});
            }}
        }).detach();
    });
}

#[derive(Clone, Copy, PartialEq)]
enum HistTab {
    Account,
    Device,
    Searches,
}

pub struct HistoryPage {
    filter: Entity<InputState>,
    scroll: ScrollHandle,
    cursor: Option<store::HistoryCursor>,
    previous: Vec<Option<store::HistoryCursor>>,
    last_filter: String,
    tab: HistTab,
    /// the signed-in account's YouTube watch history
    yt: Option<Load<Vec<crate::api::types::VideoItem>>>,
    yt_cont: Option<String>,
    yt_loading_more: bool,
}

fn only_videos(items: Vec<crate::api::types::Item>) -> impl Iterator<Item = crate::api::types::VideoItem> {
    items.into_iter().filter_map(|i| if let crate::api::types::Item::Video(v) = i { Some(v) } else { None })
}

impl HistoryPage {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder("Search history"));
        cx.observe(&filter, |_, _, cx| cx.notify()).detach();
        let signed_in = crate::api::auth::signed_in();
        let mut s = Self {
            filter,
            scroll: ScrollHandle::new(),
            cursor: None,
            previous: Vec::new(),
            last_filter: String::new(),
            tab: if signed_in { HistTab::Account } else { HistTab::Device },
            yt: None,
            yt_cont: None,
            yt_loading_more: false,
        };
        if signed_in {
            crate::ui::app::sync_account_history(cx);
            s.yt = Some(Load::Loading);
            cx.spawn(async move |this, cx| {
                let res = blocking(crate::api::auth::history).await;
                let _ = this.update(cx, |t, cx| {
                    t.yt = Some(match res {
                        Ok(page) => {
                            t.yt_cont = page.continuation;
                            Load::Ready(only_videos(page.items).collect())
                        }
                        Err(e) => Load::Error(e.to_string()),
                    });
                    cx.notify();
                });
            })
            .detach();
        }
        s
    }

    fn load_more_yt(&mut self, cx: &mut Context<Self>) {
        let Some(tok) = self.yt_cont.take() else {
            self.yt_loading_more = false;
            return;
        };
        cx.spawn(async move |this, cx| {
            let res = blocking(move || crate::api::auth::browse_continue(&tok)).await;
            let _ = this.update(cx, |t, cx| {
                t.yt_loading_more = false;
                if let Ok(page) = res {
                    t.yt_cont = page.continuation;
                    if let Some(Load::Ready(list)) = &mut t.yt {
                        let mut seen: std::collections::HashSet<String> = list.iter().map(|v| v.id.clone()).collect();
                        list.extend(only_videos(page.items).filter(|v| seen.insert(v.id.clone())));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn account_list(&mut self, q: &str, cx: &mut Context<Self>) -> Div {
        let mut list = div().flex().flex_col().gap_4().flex_1().min_w_0();
        let has_more = self.yt_cont.is_some();
        let shown: Vec<crate::api::types::VideoItem> = match &self.yt {
            None => return list.child(empty_state("history", "Sign in to see your YouTube watch history", "", cx)),
            Some(Load::Loading) => return list.child(loading_row(cx)),
            Some(Load::Error(e)) => {
                let e = e.clone();
                return list.child(empty_state("cloud-off", "Could not load your YouTube history", &e, cx));
            }
            Some(Load::Ready(videos)) => {
                let ql = q.to_lowercase();
                videos.iter().filter(|v| ql.is_empty() || v.title.to_lowercase().contains(&ql) || v.channel_name.to_lowercase().contains(&ql)).cloned().collect()
            }
        };
        if shown.is_empty() {
            list = list.child(empty_state("history", if q.is_empty() { "Your YouTube watch history is empty" } else { "No matches" }, "", cx));
        }
        for v in &shown {
            let id = v.id.clone();
            list = list.child(
                div()
                    .flex()
                    .items_start()
                    .gap_2()
                    .child(div().flex_1().min_w_0().child(video_row(v, px(246.), cx)))
                    .child(icon_button(SharedString::from(format!("yhx-{}", v.id)), "x", cx).on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.remove_account_entry(id.clone(), cx);
                    }))),
            );
        }
        if has_more {
            list = list.child(loading_row(cx));
        }
        list
    }

    /// Removes an entry from the YouTube history (and this device's), restoring it if that fails.
    fn remove_account_entry(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(Load::Ready(list)) = &mut self.yt else { return };
        let Some(pos) = list.iter().position(|v| v.id == id) else { return };
        let removed = list.remove(pos);
        store::history_remove(&id);
        cx.default_global::<Watched>().0.remove(&id);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let id2 = id.clone();
            let res = blocking(move || crate::api::auth::remove_from_history(&id2)).await;
            let _ = this.update(cx, |t, cx| match res {
                Ok(()) => toast(cx, "Removed from watch history"),
                Err(e) => {
                    if let Some(Load::Ready(list)) = &mut t.yt {
                        list.insert(pos.min(list.len()), removed);
                    }
                    toast(cx, format!("Couldn't remove it from YouTube: {}", crate::ui::friendly_error(&e.to_string())));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn search_list(&mut self, q: &str, cx: &mut Context<Self>) -> Div {
        let p = pal(cx);
        let mut list = div().flex().flex_col().gap_1().flex_1().min_w_0();
        let ql = q.to_lowercase();
        let items: Vec<String> = store::search_history("", 500).into_iter().filter(|s| ql.is_empty() || s.to_lowercase().contains(&ql)).collect();
        if items.is_empty() {
            return list.child(empty_state("search", if q.is_empty() { "No searches yet" } else { "No matches" }, "Searches made in this app show here", cx));
        }
        for (i, item) in items.into_iter().enumerate() {
            let (a, b) = (item.clone(), item.clone());
            list = list.child(
                div()
                    .id(SharedString::from(format!("sh-{i}")))
                    .flex()
                    .items_center()
                    .gap_3()
                    .px_3()
                    .py_2()
                    .rounded_lg()
                    .cursor_pointer()
                    .hover(|d| d.bg(p.hover))
                    .on_click(move |_, window, cx| navigate(Route::Search(a.clone()), window, cx))
                    .child(icon("history").size_4().text_color(p.text2))
                    .child(div().flex_1().min_w_0().truncate().text_color(p.text).child(item))
                    .child(icon_button(SharedString::from(format!("shx-{i}")), "x", cx).on_click(cx.listener(move |_, _, _, cx| {
                        cx.stop_propagation();
                        store::search_history_remove(&b);
                        cx.notify();
                    }))),
            );
        }
        list
    }
}

fn loading_row(cx: &App) -> Div {
    let p = pal(cx);
    div().py_6().flex().justify_center().text_color(p.text2).child("Loading…")
}

impl Render for HistoryPage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = pal(cx);
        let s = store::settings_snapshot();
        let q = self.filter.read(cx).value().to_string();
        if q != self.last_filter {
            self.last_filter=q.clone(); self.cursor=None; self.previous.clear();
        }
        if near_bottom(&self.scroll, 800.0) {
            match self.tab {
                HistTab::Account if !self.yt_loading_more && self.yt_cont.is_some() => {
                    self.yt_loading_more = true;
                    cx.defer_in_entity(|t, cx| t.load_more_yt(cx));
                }
                _ => {}
            }
        }
        let width = content_width(cx).min(px(1100.));
        let signed_in = crate::api::auth::signed_in();
        let mut tabs = div().flex().flex_wrap().gap_2();
        let tab_defs: Vec<(HistTab, &str)> = if signed_in {
            vec![(HistTab::Account, "YouTube history"), (HistTab::Device, "On this device"), (HistTab::Searches, "Searches")]
        } else {
            vec![(HistTab::Device, "Watched"), (HistTab::Searches, "Searches")]
        };
        for (t, label) in tab_defs {
            tabs = tabs.child(chip(SharedString::from(format!("ht-{label}")), label, self.tab == t, cx).on_click(cx.listener(move |this, _, _, cx| {
                this.tab = t;
                cx.notify();
            })));
        }
        let (entries,next,page_error) = if self.tab == HistTab::Device {
            match store::history_page(&q,self.cursor.as_ref(),100) {
                Ok((rows,next))=>(rows,next,false),Err(_)=>(Vec::new(),None,true),
            }
        }else{(Vec::new(),None,false)};
        let mut list = div().flex().flex_col().gap_4().flex_1().min_w_0();
        let mut cur_day = String::new();
        for h in &entries {
            let day = chrono::DateTime::from_timestamp(h.watched_at, 0)
                .map(|d| d.with_timezone(&chrono::Local).format("%A, %B %-d, %Y").to_string())
                .unwrap_or_default();
            if day != cur_day {
                list = list.child(div().pt_4().text_lg().font_weight(FontWeight::BOLD).text_color(p.text).child(day.clone()));
                cur_day = day;
            }
            let id = h.video.id.clone();
            list = list.child(
                div()
                    .flex()
                    .items_start()
                    .gap_2()
                    .child(div().flex_1().min_w_0().child(video_row(&h.video, px(246.), cx)))
                    .child(icon_button(SharedString::from(format!("hx-{}", h.video.id)), "x", cx).on_click(cx.listener(move |_, _, _, cx| {
                        cx.stop_propagation();
                        store::history_remove(&id);
                        cx.default_global::<Watched>().0.remove(&id);
                        crate::ui::app::refresh_all_pages(cx);
                    }))),
            );
        }
        if self.tab == HistTab::Account {
            list = self.account_list(&q, cx);
        } else if self.tab == HistTab::Searches {
            list = self.search_list(&q, cx);
        } else if page_error {
            list=list.child(empty_state("history","Could not read local history","Your database has not been changed.",cx));
        } else if entries.is_empty() {
            list = list.child(empty_state("history", if q.is_empty() { "Your watch history is empty" } else { "No matches" }, "", cx));
        }
        if self.tab==HistTab::Device {
            let mut controls=div().flex().flex_wrap().items_center().gap_3().p_3().rounded_lg().bg(p.surface);
            controls=controls.child(div().text_sm().text_color(p.text2).child(format!("Page {} · {} videos",self.previous.len()+1,entries.len())));
            if !self.previous.is_empty() {
                controls=controls.child(pill("history-previous",Some("chevron-left"),"Newer",cx).on_click(cx.listener(|this,_,_,cx|{
                    if let Some(previous)=this.previous.pop(){this.cursor=previous;this.scroll=ScrollHandle::new();cx.notify();}
                })));
            }
            if let Some(next)=next {
                controls=controls.child(pill("history-next",Some("chevron-right"),"Older",cx).on_click(cx.listener(move |this,_,_,cx|{
                    this.previous.push(this.cursor.clone());this.cursor=Some(next.clone());this.scroll=ScrollHandle::new();cx.notify();
                })));
            }
            list=list.child(controls);
        }
        let compact=width<px(800.);
        let side = div()
            .flex()
            .flex_col()
            .gap_4()
            .w(if compact {(width-px(48.)).max(px(240.))}else{px(320.)})
            .flex_none()
            .child(div().flex().items_center().gap_2().border_b_1().border_color(p.border).pb_1().child(icon("search").size_4().text_color(p.text2)).child(Input::new(&self.filter).appearance(false).cleanable(true)))
            .child(
                pill("h-clear", Some("trash-2"), "Clear all watch history", cx).on_click(|_, window, cx| {
                    confirm("Clear watch history?", "All watch history on this device and resume positions will be deleted.", "Clear", window, cx, |_, cx| {
                        store::history_clear();
                        cx.default_global::<Watched>().0.clear();
                        crate::ui::app::refresh_all_pages(cx);
                    });
                }),
            )
            .child(
                pill("h-pause", Some(if s.history_enabled { "pause" } else { "play" }), if s.history_enabled { "Pause watch history" } else { "Turn on watch history" }, cx).on_click(cx.listener(|_, _, _, cx| {
                    store::update_settings(|s| s.history_enabled ^= true);
                    cx.notify();
                })),
            )
            .child(
                pill("h-search", Some("search-x"), "Clear search history", cx).on_click(cx.listener(|_, _, _, cx| {
                    store::search_history_clear();
                    toast(cx, "Search history cleared");
                    cx.notify();
                })),
            );
        page_scroll("hist-scroll", &self.scroll).child(
            div().flex().justify_center().px_6().pt_6().pb_24().child(
                div()
                    .w(width)
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(workspace_header("History", "Review and manage your watch and search history", "history", cx))
                    .child(tabs)
                    .child(div().flex().gap_8().when(compact,|d|d.flex_col()).child(side).child(list)),
            ),
        )
    }
}

pub struct LibraryPage {
    scroll: ScrollHandle,
    filter: Entity<InputState>,
    /// the signed-in account's YouTube playlists
    yt: Option<Load<Vec<crate::api::types::PlaylistItem>>>,
    catalog:crate::wetube_catalog::Catalog,
    saved_catalog:crate::wetube_catalog::Catalog,
    account_catalog:crate::wetube_catalog::Catalog,
    vault_open:bool,
}

impl LibraryPage {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder("Search library and history"));
        cx.observe(&filter, |_, _, cx| cx.notify()).detach();
        let mut s = Self { scroll: ScrollHandle::new(), filter, yt: None, catalog:Default::default(), saved_catalog:Default::default(),account_catalog:Default::default(),vault_open:false };
        if crate::api::auth::signed_in() {
            s.yt = Some(Load::Loading);
            cx.spawn(async move |this, cx| {
                let res = blocking(crate::api::auth::my_playlists).await;
                let _ = this.update(cx, |t, cx| {
                    t.yt = Some(match res {
                        Ok(l) => Load::Ready(l),
                        Err(e) => Load::Error(e.to_string()),
                    });
                    cx.notify();
                });
            })
            .detach();
        }
        s
    }
}

impl Render for LibraryPage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = pal(cx);
        let layout=workspace_surface(crate::wetube_workspace::Workspace::Library,cx);
        let width=px(layout.width);
        let (_, w) = grid_columns(width,layout.card_min);
        let q = self.filter.read(cx).value().trim().to_lowercase();
        self.catalog.context(&q);self.saved_catalog.context(&q);self.account_catalog.context(&q);
        let local=store::local_playlist_page(&q,self.catalog.page,48);
        let local_error=local.is_err();
        let (local_page,pls,playlist_count,total_videos)=match local{Ok(p)=>(p.window,p.rows,p.playlists,p.entries),Err(_)=>(crate::wetube_catalog::Window::new(0,0,48),Vec::new(),0,0)};
        self.catalog.page=local_page.page;let count=local_page.total;
        let mut cards: Vec<AnyElement> = pls.iter()
            .map(|pl| {
                let id = pl.id;
                div()
                    .id(SharedString::from(format!("lp-{id}")))
                    .flex()
                    .flex_col()
                    .gap_2()
                    .w(w)
                    .cursor_pointer()
                    .on_click(move |_, window, cx| navigate(Route::LocalPlaylist(id), window, cx))
                    .child(playlist_thumb(pl.thumbnail.clone(), Some(format!("{} videos", pl.count)), w, w * (9. / 16.), cx))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .when(pl.protected, |d| d.child(icon(if pl.name == "Watch later" { "clock" } else { "heart" }).size_4().text_color(p.text2)))
                            .child(div().text_base().font_weight(FontWeight::SEMIBOLD).text_color(p.text).child(pl.name.clone())),
                    )
                    .child(div().text_xs().text_color(p.text2).child("Local • Private"))
                    .into_any_element()
            })
            .collect();
        cards.push(
            div()
                .id("lp-new")
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_2()
                .w(w)
                .h(w * (9. / 16.))
                .rounded_xl()
                .border_2()
                .border_dashed()
                .border_color(p.border)
                .cursor_pointer()
                .hover(move |s| s.bg(p.surface))
                .child(icon("plus").size_8().text_color(p.text2))
                .child(div().text_sm().text_color(p.text2).child("New playlist"))
                .on_click(|_, window, cx| {
                    prompt_text("New playlist", "Playlist name", window, cx, |name, _, cx| {
                        store::playlist_create(&name);
                        cx.refresh_windows();
                    });
                })
                .into_any_element(),
        );
        let saved_result=store::saved_playlist_page(&q,self.saved_catalog.page,48);
        let saved_error=saved_result.is_err();let(saved_page,saved)=saved_result.unwrap_or_else(|_|(crate::wetube_catalog::Window::new(0,0,48),Vec::new()));
        self.saved_catalog.page=saved_page.page;
        let account_items=if crate::api::auth::signed_in(){self.yt.as_ref().and_then(Load::ready)}else{None};
        let mut account_collect=crate::wetube_catalog::PageCollector::new(self.account_catalog.page,48);
        if let Some(items)=account_items{for pl in items.iter().filter(|pl|pl.title.to_lowercase().contains(&q)){account_collect.push(pl);}}
        let(account_page,account_items)=account_collect.finish();self.account_catalog.page=account_page.page;
        let history:Vec<_>=store::history_page(&q,None,12).map(|(rows,_)|rows.into_iter().map(|h|h.video).collect()).unwrap_or_default();
        let recovery_enabled = store::settings_snapshot().wetube_recover_playback;
        let saved_queue=crate::wetube_occurrence::load();
        let queue_summary=match &saved_queue {
            Ok(Some((videos,selected)))=>format!("{} saved videos · selected {}: {}",videos.len(),selected+1,videos[*selected].title),
            Ok(None)=>"No saved queue yet".into(),Err(_)=>"Saved queue cannot be read; existing data is unchanged".into(),
        };
        let (_, hw) = grid_columns(width, 220.0);
        page_scroll("lib-scroll", &self.scroll).child(
            div()
                .flex()
                .flex_col()
                .gap_10()
                .px_6()
                .pt_6()
                .pb_24()
                .child(div().flex().flex_col().gap_3().p_5().rounded_xl().bg(p.surface).border_1().border_color(p.border)
                    .child(workspace_header("Your library", "Playlists, saved videos and playback recovery", "library", cx))
                    .child(div().flex().flex_wrap().gap_3()
                        .child(div().flex_1().min_w(px(132.)).p_3().rounded_lg().bg(p.surface2)
                            .child(div().text_xl().font_weight(FontWeight::BOLD).text_color(p.text).child(playlist_count.to_string()))
                            .child(div().text_xs().text_color(p.text2).child("Local playlists")))
                        .child(div().flex_1().min_w(px(132.)).p_3().rounded_lg().bg(p.surface2)
                            .child(div().text_xl().font_weight(FontWeight::BOLD).text_color(p.text).child(total_videos.to_string()))
                            .child(div().text_xs().text_color(p.text2).child("Saved entries on this device"))))
                    .child(div().flex().flex_wrap().gap_2()
                        .child(pill("lib-go-history", Some("history"), "Watch history", cx).on_click(|_, window, cx| navigate(Route::History, window, cx)))
                        .child(pill("lib-import-links",Some("upload"),"Import video links",cx).on_click(|_,_,cx|import_links(cx)))
                        .child(pill("lib-new-playlist", Some("plus"), "New playlist", cx).on_click(|_, window, cx| {
                            prompt_text("New playlist", "Playlist name", window, cx, |name, _, cx| { store::playlist_create(&name); cx.refresh_windows(); });
                        })))
                    .child(div().flex().flex_wrap().items_center().gap_2()
                        .child(pill("lib-vault-toggle",Some(if self.vault_open{"chevron-up"}else{"chevron-down"}),if self.vault_open{"Hide collection vault"}else{"Collection vault"},cx).on_click(cx.listener(|this,_,_,cx|{this.vault_open^=true;cx.notify();})))
                        .child(div().text_xs().text_color(p.text2).child("Inspect, export or restore local playlist archives")))
                    .when(self.vault_open,|d|d.child(div().flex().flex_col().gap_2().p_4().rounded_xl().border_1().border_color(p.border).bg(p.surface2)
                        .child(section_title("Collection vault",cx))
                        .child(div().text_sm().text_color(p.text2).child("Move your local playlists between devices without exporting account settings or credentials."))
                        .child(div().flex().flex_wrap().gap_2()
                            .child(pill("lib-export-archive",Some("download"),"Export playlist archive",cx).on_click(|_,_,cx|export_collection_archive(None,cx)))
                            .child(pill("lib-inspect-archive",Some("search"),"Inspect archive",cx).on_click(|_,_,cx|inspect_collection_archive(cx)))
                            .child(pill("lib-restore-archive",Some("upload"),"Restore archive",cx).on_click(|_,window,cx|restore_collection_archive(window,cx))))
                        .child(div().text_xs().text_color(p.text2).child("Unencrypted JSON · 16 MiB maximum · up to 50,000 video entries · restores create copies"))))
                    .child(div().flex().items_center().gap_2().child(icon("search").size_4().text_color(p.text2)).child(Input::new(&self.filter).appearance(false).cleanable(true)))
                    .child(div().text_xs().text_color(p.text2).child(format!("{count} matching · {playlist_count} local playlists")))
                    .child(div().flex().flex_col().gap_2().p_3().rounded_lg().bg(p.surface2)
                        .child(section_title("Saved queue",cx)).child(div().text_sm().text_color(p.text2).child(queue_summary))
                        .child(div().flex().flex_wrap().gap_2().when(saved_queue.as_ref().is_ok_and(|q|q.is_some()),|d|d.child(pill("lib-clear-queue",Some("trash-2"),"Clear saved queue",cx).on_click(|_,window,cx|crate::ui::app::confirm("Clear saved queue?","The stored queue is removed; current playback is unchanged.","Clear queue",window,cx,|_,cx|{if crate::wetube_occurrence::clear(){cx.refresh_windows();}else{toast(cx,"Could not clear saved queue");}}))))))
                    .child(div().flex().flex_wrap().items_center().gap_2().child(pill("wetube-restore-queue", Some("list-video"), "Play saved queue", cx).on_click(|_, window, cx| {
                        match crate::wetube_occurrence::load() {
                            Ok(Some((videos, selected))) => {
                                let id = videos[selected].id.clone();
                                crate::player::controller::player(cx).update(cx, |p, cx| { p.queue = videos; p.play_queue_index(selected, cx); });
                                navigate(Route::Watch { id, playlist: None, start: None }, window, cx);
                            }
                            Ok(None) => toast(cx, "No saved queue. Save one from the watch page."),
                            Err(e) => toast(cx, e.to_string()),
                        }
                    })).child(div().text_xs().text_color(p.text2).child("Restore explicitly; never starts on launch")))
                    .when(recovery_enabled, |d| d.child(div().flex().flex_wrap().items_center().gap_2()
                        .child(pill("wetube-resume-recovery", Some("history"), "Resume last playback", cx).on_click(|_, window, cx| {
                            match crate::wetube_recovery::load() {
                                Ok(Some(r)) => {
                                    let video = r.queue[r.selected].clone();
                                    let id = video.id.clone();
                                    crate::player::controller::player(cx).update(cx, |p, cx| {
                                        p.queue = r.queue; p.queue_pos = Some(r.selected); p.play(video, Some(r.position), cx);
                                    });
                                    navigate(Route::Watch { id, playlist: None, start: None }, window, cx);
                                }
                                Ok(None) => toast(cx, "No recovery snapshot yet"),
                                Err(e) => toast(cx, e.to_string()),
                            }
                        })).child(div().text_xs().text_color(p.text2).child("Private checkpoint · up to 200 items")))))
                .child(div().flex().flex_col().gap_4().child(section_title("On this computer",cx)).child(grid(cards,width)).child(catalog_nav("library-local",local_page,cx,|this,n|{this.catalog.page=n;})))
                .when(!history.is_empty(), |d| {
                    d.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_4()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(section_title("History", cx))
                                    .child(pill("lib-hist", None, "View all", cx).on_click(|_, window, cx| navigate(Route::History, window, cx))),
                            )
                            .child(div().flex().flex_wrap().gap_4().children(history.iter().take(6).map(|v| video_card(v, hw, true, cx)))),
                    )
                })
                .when(local_error||saved_error,|d|d.child(error_state("Could not read the local collection. Stored data was not modified.",cx)))
                .when_some(self.yt.as_ref().filter(|_|crate::api::auth::signed_in()).map(|l| match l {
                    Load::Loading => spinner(cx).into_any_element(),
                    Load::Error(e) => div().text_sm().text_color(p.text2).child(format!("Could not load your YouTube playlists: {e}")).into_any_element(),
                    Load::Ready(l) if l.is_empty() => div().text_sm().text_color(p.text2).child("No playlists on your account yet").into_any_element(),
                    Load::Ready(_) => grid(account_items.iter().map(|pl| playlist_card(pl, w, cx)).collect(), width).into_any_element(),
                }), |d, body| {
                    d.child(div().flex().flex_col().gap_4().child(section_title("Your YouTube playlists", cx)).child(body).child(catalog_nav("library-account",account_page,cx,|this,n|{this.account_catalog.page=n;})))
                })
                .when(!saved.is_empty(), |d| {
                    d.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_4()
                            .child(section_title("Saved playlists", cx))
                            .child(grid(saved.iter().map(|pl| playlist_card(pl, w, cx)).collect(), width)).child(catalog_nav("library-saved",saved_page,cx,|this,n|{this.saved_catalog.page=n;})),
                    )
                }),
        )
    }
}
