use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use wasm_bindgen::closure::Closure;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::{
    Blob, BlobPropertyBag, CanvasRenderingContext2d, ClipboardEvent, DataTransfer, Document,
    DragEvent, Element, Event, File, FileReader, HtmlAnchorElement, HtmlCanvasElement, HtmlElement,
    HtmlImageElement, HtmlInputElement, HtmlTextAreaElement, KeyboardEvent, MouseEvent, Window,
};

use crate::icons::icon;
use crate::model::{normalize, Note, Session, State, Theme, SAVE_DELAY_MS};
use crate::storage;
use crate::util::{self, plural};
use crate::{edit, markdown};

const MOBILE_BREAKPOINT: f64 = 780.0;
/// Longest side of an inserted raster image, in CSS pixels.
const MAX_IMAGE_SIDE: u32 = 1400;
/// Data URL budget per image so `localStorage` does not fill up at once.
const MAX_IMAGE_CHARS: usize = 700_000;
/// Total budget for the stored image library, in characters.
const MAX_IMAGE_STORE: usize = 4_000_000;

pub fn mount() -> Result<(), JsValue> {
    let window = web_sys::window().ok_or_else(|| JsValue::from_str("window недоступен"))?;
    let document = window
        .document()
        .ok_or_else(|| JsValue::from_str("document недоступен"))?;
    let root = document
        .get_element_by_id("app")
        .ok_or_else(|| JsValue::from_str("не найден #app"))?;

    let loaded = storage::load();
    set_theme(&document, loaded.theme);
    root.set_inner_html(&skeleton());

    let app = App::new(window, document, root, loaded.state, loaded.theme);
    app.adopt_stored_images();
    app.render_all();
    app.wire()?;

    if loaded.storage_ok {
        let write = {
            let state = app.state.borrow();
            storage::write_state(&state)
        };
        if write.is_err() {
            app.set_status("ошибка", "is-error");
        }
    } else {
        app.set_status("без сохранения", "is-error");
    }

    app.focus_if_wide();
    Ok(())
}

fn set_theme(document: &Document, theme: Theme) {
    if let Some(root) = document.document_element() {
        let _ = root.set_attribute("data-theme", theme.as_str());
    }
    if let Ok(Some(meta)) = document.query_selector("meta[name=\"theme-color\"]") {
        let _ = meta.set_attribute(
            "content",
            match theme {
                Theme::Light => "#fbfaf7",
                Theme::Dark => "#0c0c0c",
            },
        );
    }
}

fn skeleton() -> String {
    format!(
        r##"<div class="app" id="shell" data-sidebar="open" data-split="off" data-preview="off">
  <aside class="rail" aria-label="Быстрые действия">
    <span class="rail__brand" aria-hidden="true">p<span>.</span></span>
    <button class="rail__btn rail__btn--new" type="button" data-act="new" title="Новая заметка (Ctrl+Alt+N)" aria-label="Новая заметка">{plus}</button>
    <button class="rail__btn" id="sidebar-toggle" type="button" data-act="sidebar" title="Скрыть список (Ctrl+\)" aria-label="Скрыть список заметок" aria-pressed="true">{panel}</button>
    <span class="rail__spacer"></span>
    <button class="rail__btn" id="theme-toggle" type="button" data-act="theme" title="Тёмная тема" aria-label="Сменить тему">{moon}</button>
  </aside>

  <aside class="sidebar" id="sidebar" aria-label="Список заметок">
    <div class="sidebar__inner">
      <div class="sidebar__head">
        <span class="sidebar__title">заметки</span>
        <span class="sidebar__count" id="note-count">0</span>
      </div>
      <div class="sidebar__list" id="note-list" role="list"></div>
      <div class="sidebar__foot">
        <span class="sidebar__local">локально</span>
        <span id="sidebar-meta">0 заметок</span>
      </div>
    </div>
  </aside>

  <div class="scrim" data-act="sidebar-close" aria-hidden="true"></div>

  <main class="workspace">
    <header class="topbar">
      <span class="wordmark">plain<span>.</span></span>
      <span class="save-state" id="save-state" aria-live="polite">локально</span>
      <nav class="topbar__actions" aria-label="Действия">
        <button class="action" id="preview-toggle" type="button" data-act="preview" aria-pressed="false" title="Показать markdown-просмотр">
          {eye}<span class="action__label">md</span>
        </button>
        <button class="action" id="split-toggle" type="button" data-act="split" aria-pressed="false" title="Разделить экран (Ctrl+Alt+2)">
          {split}<span class="action__label">две</span>
        </button>
        <button class="action" type="button" data-act="import" title="Импортировать .md">
          {upload}<span class="action__label">import</span>
        </button>
        <button class="action" id="image-button" type="button" data-act="image" title="Вставить изображение (Ctrl+V или перетащите файл)">
          {image}<span class="action__label">img</span>
        </button>
        <button class="action" type="button" data-act="export" title="Скачать .md (Ctrl+S)">
          {download}<span class="action__label">export</span>
        </button>
        <button class="action" type="button" data-act="clear" title="Очистить заметку">
          {trash}<span class="action__label">clear</span>
        </button>
      </nav>
    </header>

    <input class="file-input" id="import-file" type="file" accept=".md,.markdown,text/markdown,text/plain" hidden>
    <input class="file-input" id="image-file" type="file" accept="image/*" hidden>

    <div class="panes" id="panes" data-split="off">
      <section class="pane pane--first is-active" data-pane="0" aria-label="Заметка 1">
        <div class="pane__paper">
          <label class="sr-only" for="editor-0">Заметка 1</label>
          <textarea class="editor" id="editor-0" data-editor="0" spellcheck="true" autocomplete="off" placeholder="Начните печатать. Всё сохраняется в этом браузере."></textarea>
          <article class="preview" id="preview-0" data-preview="0" aria-hidden="true"></article>
          <div class="cursor-mirror" id="mirror-0" aria-hidden="true"></div>
          <div class="cursor-layer" id="layer-0" aria-hidden="true"></div>
        </div>
        <footer class="pane__foot">
          <span id="counts-0">0 слов · 0 символов · 0 мин</span>
          <span class="pane__hint" id="hint-0">autosave · ctrl+s export · Alt+клик — курсор</span>
        </footer>
      </section>

      <section class="pane pane--second" data-pane="1" aria-label="Заметка 2" aria-hidden="true">
        <div class="pane__paper">
          <label class="sr-only" for="editor-1">Заметка 2</label>
          <textarea class="editor" id="editor-1" data-editor="1" spellcheck="true" autocomplete="off" placeholder="Вторая заметка. Она сохраняется отдельно."></textarea>
          <article class="preview" id="preview-1" data-preview="1" aria-hidden="true"></article>
          <div class="cursor-mirror" id="mirror-1" aria-hidden="true"></div>
          <div class="cursor-layer" id="layer-1" aria-hidden="true"></div>
        </div>
        <footer class="pane__foot">
          <span id="counts-1">0 слов · 0 символов · 0 мин</span>
          <span class="pane__hint" id="hint-1">вторая половина · Alt+клик — курсор</span>
        </footer>
      </section>
    </div>
  </main>
</div>"##,
        plus = icon("plus", "icon--lg"),
        panel = icon("panel", ""),
        moon = icon("moon", ""),
        eye = icon("eye", ""),
        split = icon("split", ""),
        upload = icon("upload", ""),
        image = icon("image", ""),
        download = icon("download", ""),
        trash = icon("trash", ""),
    )
}

struct App {
    window: Window,
    document: Document,
    root: Element,
    shell: Element,
    sidebar: Element,
    list: Element,
    note_count: Element,
    sidebar_meta: Element,
    save_state: Element,
    split_button: Element,
    preview_button: Element,
    sidebar_button: Element,
    theme_button: Element,
    panes_container: Element,
    import_input: HtmlInputElement,
    import_reader: RefCell<Option<FileReader>>,
    image_input: HtmlInputElement,
    image_reader: RefCell<Option<FileReader>>,
    images: RefCell<HashMap<String, String>>,
    panes: Vec<Element>,
    editors: Vec<HtmlTextAreaElement>,
    previews: Vec<Element>,
    pane_counts: Vec<Element>,
    state: RefCell<State>,
    theme: Cell<Theme>,
    save_timer: Cell<Option<i32>>,
    status_timer: Cell<Option<i32>>,
    save_due_at: Cell<f64>,
    status_due_at: Cell<f64>,
    save_callback: RefCell<Option<Closure<dyn FnMut()>>>,
    status_callback: RefCell<Option<Closure<dyn FnMut()>>>,
    self_ref: RefCell<Weak<App>>,
    closures: RefCell<Vec<Closure<dyn FnMut(Event)>>>,
    drag_id: RefCell<Option<String>>,
    mirrors: Vec<Element>,
    cursor_layers: Vec<Element>,
    pane_hints: Vec<Element>,
    /// Extra caret positions (byte offsets) per pane, created with Alt+Click.
    extra_cursors: RefCell<[Vec<usize>; 2]>,
    /// Last known editor values, used to derive what was typed at the primary caret.
    prev_values: RefCell<[String; 2]>,
    last_delete_forward: Cell<bool>,
}

impl App {
    fn new(
        window: Window,
        document: Document,
        root: Element,
        state: State,
        theme: Theme,
    ) -> Rc<Self> {
        let shell = query_el(&root, ".app");
        let sidebar = query_el(&root, "#sidebar");
        let list = query_el(&root, "#note-list");
        let note_count = query_el(&root, "#note-count");
        let sidebar_meta = query_el(&root, "#sidebar-meta");
        let save_state = query_el(&root, "#save-state");
        let split_button = query_el(&root, "#split-toggle");
        let preview_button = query_el(&root, "#preview-toggle");
        let sidebar_button = query_el(&root, "#sidebar-toggle");
        let theme_button = query_el(&root, "#theme-toggle");
        let panes_container = query_el(&root, "#panes");
        let import_input = query_typed::<HtmlInputElement>(&root, "#import-file");
        let image_input = query_typed::<HtmlInputElement>(&root, "#image-file");

        let panes = vec![
            query_el(&root, ".pane[data-pane=\"0\"]"),
            query_el(&root, ".pane[data-pane=\"1\"]"),
        ];
        let editors = vec![
            query_typed::<HtmlTextAreaElement>(&root, "#editor-0"),
            query_typed::<HtmlTextAreaElement>(&root, "#editor-1"),
        ];
        let previews = vec![query_el(&root, "#preview-0"), query_el(&root, "#preview-1")];
        let pane_counts = vec![query_el(&root, "#counts-0"), query_el(&root, "#counts-1")];
        let mirrors = vec![query_el(&root, "#mirror-0"), query_el(&root, "#mirror-1")];
        let cursor_layers = vec![query_el(&root, "#layer-0"), query_el(&root, "#layer-1")];
        let pane_hints = vec![query_el(&root, "#hint-0"), query_el(&root, "#hint-1")];

        let app = Rc::new(Self {
            window,
            document,
            root,
            shell,
            sidebar,
            list,
            note_count,
            sidebar_meta,
            save_state,
            split_button,
            preview_button,
            sidebar_button,
            theme_button,
            panes_container,
            import_input,
            import_reader: RefCell::new(None),
            image_input,
            image_reader: RefCell::new(None),
            images: RefCell::new(storage::load_images()),
            panes,
            editors,
            previews,
            pane_counts,
            state: RefCell::new(state),
            theme: Cell::new(theme),
            save_timer: Cell::new(None),
            status_timer: Cell::new(None),
            save_due_at: Cell::new(0.0),
            status_due_at: Cell::new(0.0),
            save_callback: RefCell::new(None),
            status_callback: RefCell::new(None),
            self_ref: RefCell::new(Weak::new()),
            closures: RefCell::new(Vec::new()),
            drag_id: RefCell::new(None),
            mirrors,
            cursor_layers,
            pane_hints,
            extra_cursors: RefCell::new([Vec::new(), Vec::new()]),
            prev_values: RefCell::new([String::new(), String::new()]),
            last_delete_forward: Cell::new(false),
        });
        *app.self_ref.borrow_mut() = Rc::downgrade(&app);
        app
    }

    fn wire(&self) -> Result<(), JsValue> {
        let this = self
            .self_ref
            .borrow()
            .upgrade()
            .ok_or_else(|| JsValue::from_str("app"))?;

        let save_weak = Rc::downgrade(&this);
        let save_callback = Closure::<dyn FnMut()>::new(move || {
            if let Some(app) = save_weak.upgrade() {
                app.on_save_timer();
            }
        });
        self.save_callback.borrow_mut().replace(save_callback);

        let status_weak = Rc::downgrade(&this);
        let status_callback = Closure::<dyn FnMut()>::new(move || {
            if let Some(app) = status_weak.upgrade() {
                app.on_status_timer();
            }
        });
        self.status_callback.borrow_mut().replace(status_callback);

        let click_this = Rc::clone(&this);
        let click = Closure::<dyn FnMut(Event)>::new(move |event: Event| {
            click_this.on_click(event);
        });
        self.root
            .add_event_listener_with_callback("click", click.as_ref().unchecked_ref())?;
        self.closures.borrow_mut().push(click);

        let drag_start_this = Rc::clone(&this);
        let drag_start = Closure::<dyn FnMut(Event)>::new(move |event: Event| {
            drag_start_this.on_drag_start(event);
        });
        self.list
            .add_event_listener_with_callback("dragstart", drag_start.as_ref().unchecked_ref())?;
        self.closures.borrow_mut().push(drag_start);

        let drag_over_this = Rc::clone(&this);
        let drag_over = Closure::<dyn FnMut(Event)>::new(move |event: Event| {
            drag_over_this.on_drag_over(event);
        });
        self.list
            .add_event_listener_with_callback("dragover", drag_over.as_ref().unchecked_ref())?;
        self.closures.borrow_mut().push(drag_over);

        let drop_this = Rc::clone(&this);
        let drop = Closure::<dyn FnMut(Event)>::new(move |event: Event| {
            drop_this.on_drop(event);
        });
        self.list
            .add_event_listener_with_callback("drop", drop.as_ref().unchecked_ref())?;
        self.closures.borrow_mut().push(drop);

        let drag_end_this = Rc::clone(&this);
        let drag_end = Closure::<dyn FnMut(Event)>::new(move |event: Event| {
            drag_end_this.on_drag_end(event);
        });
        self.list
            .add_event_listener_with_callback("dragend", drag_end.as_ref().unchecked_ref())?;
        self.closures.borrow_mut().push(drag_end);

        let input_this = Rc::clone(&this);
        let input = Closure::<dyn FnMut(Event)>::new(move |event: Event| {
            input_this.on_input(event);
        });
        self.root
            .add_event_listener_with_callback("input", input.as_ref().unchecked_ref())?;
        self.closures.borrow_mut().push(input);

        let focus_this = Rc::clone(&this);
        let focus = Closure::<dyn FnMut(Event)>::new(move |event: Event| {
            focus_this.on_focus_in(event);
        });
        self.root
            .add_event_listener_with_callback("focusin", focus.as_ref().unchecked_ref())?;
        self.closures.borrow_mut().push(focus);

        let blur_this = Rc::clone(&this);
        let blur = Closure::<dyn FnMut(Event)>::new(move |event: Event| {
            blur_this.on_focus_out(event);
        });
        self.root
            .add_event_listener_with_callback("focusout", blur.as_ref().unchecked_ref())?;
        self.closures.borrow_mut().push(blur);

        let import_this = Rc::clone(&this);
        let import = Closure::<dyn FnMut(Event)>::new(move |event: Event| {
            import_this.on_import_change(event);
        });
        self.import_input
            .add_event_listener_with_callback("change", import.as_ref().unchecked_ref())?;
        self.closures.borrow_mut().push(import);

        let image_this = Rc::clone(&this);
        let image_change = Closure::<dyn FnMut(Event)>::new(move |event: Event| {
            image_this.on_image_change(event);
        });
        self.image_input
            .add_event_listener_with_callback("change", image_change.as_ref().unchecked_ref())?;
        self.closures.borrow_mut().push(image_change);

        let image_click = Closure::<dyn FnMut(Event)>::new(|event: Event| {
            event.stop_propagation();
        });
        self.image_input
            .add_event_listener_with_callback("click", image_click.as_ref().unchecked_ref())?;
        self.closures.borrow_mut().push(image_click);

        let paste_this = Rc::clone(&this);
        let paste = Closure::<dyn FnMut(Event)>::new(move |event: Event| {
            paste_this.on_paste(event);
        });
        self.root
            .add_event_listener_with_callback("paste", paste.as_ref().unchecked_ref())?;
        self.closures.borrow_mut().push(paste);

        let file_drop_this = Rc::clone(&this);
        let file_drop = Closure::<dyn FnMut(Event)>::new(move |event: Event| {
            file_drop_this.on_file_drop(event);
        });
        self.root
            .add_event_listener_with_callback("drop", file_drop.as_ref().unchecked_ref())?;
        self.closures.borrow_mut().push(file_drop);

        let file_drag_this = Rc::clone(&this);
        let file_drag = Closure::<dyn FnMut(Event)>::new(move |event: Event| {
            file_drag_this.on_file_drag_over(event);
        });
        self.root
            .add_event_listener_with_callback("dragover", file_drag.as_ref().unchecked_ref())?;
        self.closures.borrow_mut().push(file_drag);

        // The hidden input is clicked from the toolbar button, inside the
        // delegated root click handler. Stop that synthetic click from
        // bubbling back into the same wasm-bindgen closure.
        let input_click = Closure::<dyn FnMut(Event)>::new(|event: Event| {
            event.stop_propagation();
        });
        self.import_input
            .add_event_listener_with_callback("click", input_click.as_ref().unchecked_ref())?;
        self.closures.borrow_mut().push(input_click);

        // Extra carets: Alt+Click on an editor adds or removes one, scrolling
        // keeps the overlay in sync, a plain click clears them.
        for pane in 0..2 {
            let editor = self.editors[pane].clone();

            let mouse_this = Rc::clone(&this);
            let mousedown = Closure::<dyn FnMut(Event)>::new(move |event: Event| {
                mouse_this.on_editor_mousedown(pane, event);
            });
            editor
                .add_event_listener_with_callback("mousedown", mousedown.as_ref().unchecked_ref())?;
            self.closures.borrow_mut().push(mousedown);

            let scroll_this = Rc::clone(&this);
            let scroll = Closure::<dyn FnMut(Event)>::new(move |_event: Event| {
                scroll_this.update_cursors(pane);
            });
            editor
                .add_event_listener_with_callback("scroll", scroll.as_ref().unchecked_ref())?;
            self.closures.borrow_mut().push(scroll);
        }

        let resize_this = Rc::clone(&this);
        let resize = Closure::<dyn FnMut(Event)>::new(move |_event: Event| {
            resize_this.update_cursors(0);
            resize_this.update_cursors(1);
        });
        self.window
            .add_event_listener_with_callback("resize", resize.as_ref().unchecked_ref())?;
        self.closures.borrow_mut().push(resize);

        let key_this = Rc::clone(&this);
        let key = Closure::<dyn FnMut(Event)>::new(move |event: Event| {
            key_this.on_key_down(event);
        });
        self.document
            .add_event_listener_with_callback("keydown", key.as_ref().unchecked_ref())?;
        self.closures.borrow_mut().push(key);

        let unload_this = Rc::clone(&this);
        let unload = Closure::<dyn FnMut(Event)>::new(move |_: Event| {
            unload_this.persist_quiet();
        });
        self.window
            .add_event_listener_with_callback("beforeunload", unload.as_ref().unchecked_ref())?;
        self.closures.borrow_mut().push(unload);

        Ok(())
    }

    fn now(&self) -> f64 {
        util::now_ms()
    }

    fn on_click(&self, event: Event) {
        let Some(target) = event
            .target()
            .and_then(|target| target.dyn_into::<Element>().ok())
        else {
            return;
        };

        if let Some(pane_el) = target.closest(".pane").ok().flatten() {
            if let Some(pane) = pane_el
                .get_attribute("data-pane")
                .and_then(|value| value.parse::<usize>().ok())
            {
                self.activate_pane(pane);
            }
        }

        // Task-list checkboxes in the markdown preview are real controls:
        // clicking one rewrites `[ ]` / `[x]` in the note source.
        if let Some(checkbox) = target.closest("input[type=\"checkbox\"]").ok().flatten() {
            if let Some(preview) = checkbox.closest(".preview").ok().flatten() {
                event.prevent_default();
                let pane = preview
                    .get_attribute("data-preview")
                    .and_then(|value| value.parse::<usize>().ok());
                let index = checkbox
                    .get_attribute("data-task")
                    .and_then(|value| value.parse::<usize>().ok());
                if let (Some(pane), Some(index)) = (pane, index) {
                    self.toggle_task(pane, index);
                }
                return;
            }
        }

        let Some(action_el) = target.closest("[data-act]").ok().flatten() else {
            return;
        };
        let action = action_el.get_attribute("data-act").unwrap_or_default();

        match action.as_str() {
            "new" => self.create_note(),
            "sidebar" => self.toggle_sidebar(),
            "sidebar-close" => self.set_sidebar(false, true),
            "theme" => self.toggle_theme(),
            "preview" => self.toggle_preview(),
            "split" => self.toggle_split(),
            "import" => self.open_import_dialog(),
            "image" => self.open_image_dialog(),
            "cache-clear" => self.clear_images(),
            "export" => self.export_active(),
            "clear" => self.clear_active(),
            "note-open" | "note-split" | "note-delete" | "note-rename" => {
                let Some(item) = target.closest(".note-item").ok().flatten() else {
                    return;
                };
                let Some(id) = item.get_attribute("data-id") else {
                    return;
                };
                match action.as_str() {
                    "note-open" => self.open_note(&id, None, true),
                    "note-split" => self.split_note(&id),
                    "note-rename" => self.begin_rename(&id),
                    "note-delete" => self.delete_note(&id),
                    _ => {}
                }
            }
            _ => {}
        }
    }

    /// Sidebar reordering: remember which note the pointer picked up.
    fn on_drag_start(&self, event: Event) {
        let Some(target) = event
            .target()
            .and_then(|target| target.dyn_into::<Element>().ok())
        else {
            return;
        };
        if target.closest(".note-item__rename").ok().flatten().is_some() {
            return;
        }
        let Some(item) = target.closest(".note-item").ok().flatten() else {
            return;
        };
        let Some(id) = item.get_attribute("data-id") else {
            return;
        };
        set_class(&item, "is-dragging", true);
        *self.drag_id.borrow_mut() = Some(id.clone());
        if let Ok(drag) = event.dyn_into::<DragEvent>() {
            if let Some(data) = drag.data_transfer() {
                let _ = data.set_data("text/plain", &id);
                let _ = data.set_effect_allowed("move");
            }
        }
    }

    fn on_drag_over(&self, event: Event) {
        if self.drag_id.borrow().is_none() {
            return;
        }
        let Some(drag) = event.clone().dyn_into::<DragEvent>().ok() else {
            return;
        };
        drag.prevent_default();
        if let Some(data) = drag.data_transfer() {
            let _ = data.set_drop_effect("move");
        }

        let target = event
            .target()
            .and_then(|target| target.dyn_into::<Element>().ok());
        let dragged = self.drag_id.borrow().clone();
        let mut marker: Option<(Element, bool)> = None;
        if let Some(target) = target {
            if let Some(item) = target.closest(".note-item").ok().flatten() {
                let same = dragged
                    .as_deref()
                    .zip(item.get_attribute("data-id").as_deref())
                    .map(|(a, b)| a == b)
                    .unwrap_or(false);
                if !same {
                    let after = self.pointer_after_middle(&item, &drag);
                    marker = Some((item, after));
                }
            }
        }
        self.clear_drop_marks();
        if let Some((item, after)) = marker {
            set_class(
                &item,
                if after { "is-drop-after" } else { "is-drop-before" },
                true,
            );
        }
    }

    fn on_drop(&self, event: Event) {
        let Some(dragged) = self.drag_id.borrow().clone() else {
            return;
        };
        let Some(drag) = event.clone().dyn_into::<DragEvent>().ok() else {
            return;
        };
        drag.prevent_default();
        self.clear_drop_marks();

        let target = event
            .target()
            .and_then(|target| target.dyn_into::<Element>().ok());
        let Some(target) = target else {
            return;
        };
        if let Some(item) = target.closest(".note-item").ok().flatten() {
            let Some(id) = item.get_attribute("data-id") else {
                return;
            };
            if id != dragged {
                let after = self.pointer_after_middle(&item, &drag);
                self.move_note(&dragged, &id, after);
            }
            return;
        }
        if target.closest("#note-list").ok().flatten().is_some() {
            self.move_note_to_end(&dragged);
        }
    }

    fn on_drag_end(&self, _event: Event) {
        self.clear_drop_marks();
        *self.drag_id.borrow_mut() = None;
        if let Ok(items) = self.list.query_selector_all(".note-item") {
            for index in 0..items.length() {
                if let Some(node) = items.item(index).and_then(|n| n.dyn_into::<Element>().ok()) {
                    set_class(&node, "is-dragging", false);
                }
            }
        }
    }

    fn clear_drop_marks(&self) {
        let Ok(items) = self.list.query_selector_all(".note-item") else {
            return;
        };
        for index in 0..items.length() {
            let Some(node) = items.item(index).and_then(|n| n.dyn_into::<Element>().ok()) else {
                continue;
            };
            set_class(&node, "is-drop-before", false);
            set_class(&node, "is-drop-after", false);
        }
    }

    fn pointer_after_middle(&self, item: &Element, event: &DragEvent) -> bool {
        let rect = item.get_bounding_client_rect();
        let y = f64::from(event.client_y());
        y > rect.top() + rect.height() / 2.0
    }

    fn move_note(&self, dragged: &str, target: &str, after: bool) {
        {
            let mut state = self.state.borrow_mut();
            let Some(from) = state.notes.iter().position(|note| note.id == dragged) else {
                return;
            };
            let note = state.notes.remove(from);
            let Some(mut index) = state.notes.iter().position(|note| note.id == target) else {
                state.notes.insert(from, note);
                return;
            };
            if after {
                index += 1;
            }
            state.notes.insert(index, note);
        }
        self.after_reorder();
    }

    fn move_note_to_end(&self, dragged: &str) {
        {
            let mut state = self.state.borrow_mut();
            let Some(from) = state.notes.iter().position(|note| note.id == dragged) else {
                return;
            };
            if from + 1 == state.notes.len() {
                return;
            }
            let note = state.notes.remove(from);
            state.notes.push(note);
        }
        self.after_reorder();
    }

    fn move_note_by(&self, id: &str, delta: isize) {
        {
            let mut state = self.state.borrow_mut();
            let Some(from) = state.notes.iter().position(|note| note.id == id) else {
                return;
            };
            let target = from as isize + delta;
            if target < 0 || target >= state.notes.len() as isize {
                return;
            }
            let note = state.notes.remove(from);
            state.notes.insert(target as usize, note);
        }
        self.after_reorder();
    }

    fn after_reorder(&self) {
        self.render_list();
        self.save_quiet();
        self.flash("порядок обновлён", "is-saved", 1200);
    }

    fn on_input(&self, event: Event) {
        let Some(target) = event
            .target()
            .and_then(|target| target.dyn_into::<Element>().ok())
        else {
            return;
        };
        let Some(editor_el) = target.closest("[data-editor]").ok().flatten() else {
            return;
        };
        let Some(pane) = editor_el
            .get_attribute("data-editor")
            .and_then(|value| value.parse::<usize>().ok())
        else {
            return;
        };
        let editor = self.editors.get(pane).cloned();
        if let Some(editor) = editor.as_ref() {
            if !self.extra_cursors.borrow()[pane].is_empty() {
                self.apply_extra_on_input(pane, editor);
            }
        }
        self.handle_input(pane);
        self.update_cursors(pane);
    }

    fn on_focus_in(&self, event: Event) {
        let Some(target) = event
            .target()
            .and_then(|target| target.dyn_into::<Element>().ok())
        else {
            return;
        };
        let Some(editor_el) = target.closest("[data-editor]").ok().flatten() else {
            return;
        };
        let Some(pane) = editor_el
            .get_attribute("data-editor")
            .and_then(|value| value.parse::<usize>().ok())
        else {
            return;
        };
        self.activate_pane(pane);
    }

    fn on_focus_out(&self, event: Event) {
        let Some(target) = event
            .target()
            .and_then(|target| target.dyn_into::<Element>().ok())
        else {
            return;
        };
        let Some(input_el) = target.closest(".note-item__rename").ok().flatten() else {
            return;
        };
        if input_el.closest("#note-list").ok().flatten().is_none() {
            return;
        }
        if let Ok(input) = input_el.dyn_into::<HtmlInputElement>() {
            self.commit_rename(&input);
        }
    }

    fn on_key_down(&self, event: Event) {
        let target = event
            .target()
            .and_then(|target| target.dyn_into::<Element>().ok());
        let target_editor = target
            .as_ref()
            .and_then(|el| el.closest("[data-editor]").ok().flatten())
            .and_then(|el| el.dyn_into::<HtmlTextAreaElement>().ok());
        let rename_input = target
            .as_ref()
            .and_then(|el| el.closest(".note-item__rename").ok().flatten())
            .and_then(|el| el.dyn_into::<HtmlInputElement>().ok());
        let note_item = target
            .as_ref()
            .and_then(|el| el.closest(".note-item").ok().flatten());

        let Ok(key_event) = event.dyn_into::<KeyboardEvent>() else {
            return;
        };

        let modifier = key_event.ctrl_key() || key_event.meta_key();
        let code = key_event.code();
        let key = key_event.key();

        if target_editor.is_some() {
            if key == "Backspace" {
                self.last_delete_forward.set(false);
            } else if key == "Delete" {
                self.last_delete_forward.set(true);
            }
        }

        if let Some(input) = rename_input.as_ref() {
            if key == "Enter" {
                key_event.prevent_default();
                self.commit_rename(input);
                return;
            }
            if key == "Escape" {
                key_event.prevent_default();
                self.cancel_rename(input);
                return;
            }
        }

        if key == "F2" && rename_input.is_none() {
            if let Some(item) = note_item.as_ref() {
                if let Some(id) = item.get_attribute("data-id") {
                    key_event.prevent_default();
                    self.begin_rename(&id);
                }
            }
            return;
        }

        // Alt+↑ / Alt+↓ moves the focused note inside the sidebar.
        if key_event.alt_key()
            && (key == "ArrowUp" || key == "ArrowDown")
            && rename_input.is_none()
        {
            if let Some(item) = note_item.as_ref() {
                if let Some(id) = item.get_attribute("data-id") {
                    key_event.prevent_default();
                    self.move_note_by(&id, if key == "ArrowUp" { -1 } else { 1 });
                    self.focus_note_item(&id);
                }
            }
            return;
        }

        if modifier && code == "KeyS" && !key_event.repeat() {
            key_event.prevent_default();
            self.export_active();
            return;
        }

        if modifier && key_event.alt_key() && code == "KeyN" && !key_event.repeat() {
            key_event.prevent_default();
            self.create_note();
            return;
        }

        if modifier
            && key_event.alt_key()
            && (code == "Digit2" || key == "2" || key == "@")
            && !key_event.repeat()
        {
            key_event.prevent_default();
            self.toggle_split();
            return;
        }

        if modifier && (code == "Backslash" || key == "\\" || key == "|") && !key_event.repeat() {
            key_event.prevent_default();
            self.toggle_sidebar();
            return;
        }

        if key == "Escape" {
            let pane = target_editor
                .as_ref()
                .and_then(|editor| editor.get_attribute("data-editor"))
                .and_then(|value| value.parse::<usize>().ok())
                .unwrap_or_else(|| {
                    let state = self.state.borrow();
                    if state.session.split {
                        state.session.active_pane.min(1)
                    } else {
                        0
                    }
                });
            if !self.extra_cursors.borrow()[pane].is_empty() {
                key_event.prevent_default();
                self.clear_extra_cursors(pane);
                return;
            }
            if self.is_narrow() {
                let open = { self.state.borrow().session.sidebar };
                if open {
                    self.set_sidebar(false, true);
                }
            }
            return;
        }

        if key == "Enter"
            && !modifier
            && !key_event.alt_key()
            && !key_event.shift_key()
        {
            if let Some(editor) = target_editor.as_ref() {
                let pane = editor
                    .get_attribute("data-editor")
                    .and_then(|value| value.parse::<usize>().ok())
                    .unwrap_or(0);
                if self.multi_enter(editor, pane) {
                    key_event.prevent_default();
                    return;
                }
                if self.continue_list(editor, pane) {
                    key_event.prevent_default();
                    return;
                }
            }
        }

        if key == "Tab" {
            if let Some(editor) = target_editor.as_ref() {
                let pane = editor
                    .get_attribute("data-editor")
                    .and_then(|value| value.parse::<usize>().ok())
                    .unwrap_or(0);
                if !self.extra_cursors.borrow()[pane].is_empty() {
                    self.clear_extra_cursors(pane);
                }
                if key_event.shift_key() {
                    if self.outdent_list_item(editor, pane) {
                        key_event.prevent_default();
                    }
                } else {
                    key_event.prevent_default();
                    if !self.indent_list_item(editor, pane) {
                        self.insert_two_spaces(editor, pane);
                    }
                }
            }
        }
    }

    /// Alt+Click adds an extra caret; a plain click clears every extra caret.
    fn on_editor_mousedown(&self, pane: usize, event: Event) {
        let Some(mouse) = event.clone().dyn_into::<MouseEvent>().ok() else {
            return;
        };
        if mouse.alt_key() {
            mouse.prevent_default();
            let Some(offset) = self.offset_from_point(
                pane,
                f64::from(mouse.client_x()),
                f64::from(mouse.client_y()),
            ) else {
                return;
            };
            let Some(editor) = self.editors.get(pane) else {
                return;
            };
            let value = editor.value();
            let primary_utf16 = editor.selection_start().ok().flatten().unwrap_or(0) as usize;
            let primary = util::utf16_to_byte_index(&value, primary_utf16);
            {
                let mut all = self.extra_cursors.borrow_mut();
                let list = &mut all[pane];
                if offset == primary {
                    list.retain(|c| *c != offset);
                } else if let Some(index) = list.iter().position(|c| *c == offset) {
                    list.remove(index);
                } else {
                    list.push(offset);
                    list.sort_unstable();
                }
            }
            let _ = editor.focus();
            self.update_cursors(pane);
        } else {
            self.clear_extra_cursors(pane);
        }
    }

    fn clear_extra_cursors(&self, pane: usize) {
        if pane >= 2 {
            return;
        }
        let had = !self.extra_cursors.borrow()[pane].is_empty();
        if had {
            self.extra_cursors.borrow_mut()[pane].clear();
        }
        if had {
            self.update_cursors(pane);
        }
    }

    fn update_hint(&self, pane: usize) {
        let Some(hint) = self.pane_hints.get(pane) else {
            return;
        };
        let extras = self.extra_cursors.borrow()[pane].len();
        if extras > 0 {
            let total = extras + 1;
            hint.set_text_content(Some(&format!(
                "{} {} · Esc убрать",
                total,
                plural(total, "курсор", "курсора", "курсоров")
            )));
        } else {
            hint.set_text_content(Some(if pane == 0 {
                "autosave · ctrl+s export · Alt+клик — курсор"
            } else {
                "вторая половина · Alt+клик — курсор"
            }));
        }
    }

    /// Hidden copy of the textarea used to measure caret positions.
    fn prepare_mirror(&self, pane: usize) -> Option<(Element, Element)> {
        let editor = self.editors.get(pane)?;
        let mirror = self.mirrors.get(pane)?;
        let layer = self.cursor_layers.get(pane)?;
        let computed = self.window.get_computed_style(editor).ok().flatten()?;
        let mut css = String::new();
        for prop in [
            "font-family",
            "font-size",
            "font-weight",
            "font-style",
            "letter-spacing",
            "line-height",
            "padding-top",
            "padding-right",
            "padding-bottom",
            "padding-left",
            "tab-size",
            "white-space",
            "overflow-wrap",
            "word-break",
            "box-sizing",
        ] {
            if let Ok(value) = computed.get_property_value(prop) {
                css.push_str(&format!("{prop}:{value};"));
            }
        }
        css.push_str(&format!(
            "position:absolute;left:{}px;top:{}px;width:{}px;height:auto;margin:0;border:0;\
             visibility:hidden;pointer-events:none;overflow:hidden;z-index:0;",
            editor.offset_left(),
            editor.offset_top(),
            editor.client_width()
        ));
        let _ = mirror.set_attribute("style", &css);
        Some((mirror.clone(), layer.clone()))
    }

    fn mirror_line_height(&self, mirror: &Element) -> f64 {
        self.window
            .get_computed_style(mirror)
            .ok()
            .flatten()
            .and_then(|style| style.get_property_value("line-height").ok())
            .and_then(|value| value.trim().trim_end_matches("px").parse::<f64>().ok())
            .filter(|value| *value > 0.0)
            .unwrap_or(22.0)
    }

    /// Measure where a caret sits after `prefix` inside the mirror.
    fn caret_probe(&self, mirror: &Element, prefix: &str, line_height: f64) -> Option<(f64, f64, f64)> {
        mirror.set_text_content(Some(prefix));
        let marker = self.document.create_element("span").ok()?;
        let _ = marker.set_attribute(
            "style",
            &format!("display:inline-block;width:0;height:{line_height}px;vertical-align:top;"),
        );
        marker.set_text_content(Some("\u{200b}"));
        let _ = mirror.append_child(&marker);
        let rect = marker.get_bounding_client_rect();
        Some((rect.left(), rect.top(), line_height))
    }

    fn update_cursors(&self, pane: usize) {
        let extras = self.extra_cursors.borrow()[pane].clone();
        if extras.is_empty() {
            if let Some(layer) = self.cursor_layers.get(pane) {
                layer.set_inner_html("");
            }
            self.update_hint(pane);
            return;
        }
        let Some((mirror, layer)) = self.prepare_mirror(pane) else {
            return;
        };
        layer.set_inner_html("");
        let Some(editor) = self.editors.get(pane) else {
            return;
        };
        let value = editor.value();
        let editor_rect = editor.get_bounding_client_rect();
        let layer_rect = layer.get_bounding_client_rect();
        let line_height = self.mirror_line_height(&mirror);
        let scroll_left = f64::from(editor.scroll_left());
        let scroll_top = f64::from(editor.scroll_top());
        let visible_top = editor_rect.top() - layer_rect.top();
        let visible_bottom = visible_top + f64::from(editor.client_height());
        for &offset in &extras {
            if offset > value.len() || !value.is_char_boundary(offset) {
                continue;
            }
            let Some((left, top, _height)) =
                self.caret_probe(&mirror, &value[..offset], line_height)
            else {
                continue;
            };
            let x = left - layer_rect.left() - scroll_left;
            let y = top - layer_rect.top() - scroll_top;
            if y + line_height < visible_top || y > visible_bottom {
                continue;
            }
            let Ok(caret) = self.document.create_element("span") else {
                continue;
            };
            caret.set_class_name("extra-caret");
            let _ = caret.set_attribute(
                "style",
                &format!("left:{x}px;top:{y}px;height:{line_height}px;"),
            );
            let _ = layer.append_child(&caret);
        }
        let _ = mirror.set_text_content(Some(""));
        self.update_hint(pane);
    }

    /// Translate a click inside the editor into a byte offset in its text.
    fn offset_from_point(&self, pane: usize, client_x: f64, client_y: f64) -> Option<usize> {
        let (mirror, _) = self.prepare_mirror(pane)?;
        let editor = self.editors.get(pane)?;
        let value = editor.value();
        let editor_rect = editor.get_bounding_client_rect();
        let px = client_x - editor_rect.left() + f64::from(editor.scroll_left());
        let py = client_y - editor_rect.top() + f64::from(editor.scroll_top());

        let line_height = self.mirror_line_height(&mirror);
        let (_, first_top, _) = self.caret_probe(&mirror, "", line_height)?;
        let zero_top = first_top - editor_rect.top();
        let line_index = ((py - zero_top) / line_height).floor().max(0.0);
        let line_top = zero_top + line_index * line_height;

        let mut bounds: Vec<usize> = value.char_indices().map(|(index, _)| index).collect();
        bounds.push(value.len());

        let mut lo: isize = 0;
        let mut hi: isize = bounds.len() as isize - 1;
        let mut best = 0usize;
        while lo <= hi {
            let mid = (lo + hi) / 2;
            let byte = bounds[mid as usize];
            let (left, top, _) = self.caret_probe(&mirror, &value[..byte], line_height)?;
            let x = left - editor_rect.left();
            let y = top - editor_rect.top();
            let before = if y < line_top - line_height * 0.5 {
                true
            } else if y > line_top + line_height * 0.5 {
                false
            } else {
                x <= px + 0.5
            };
            if before {
                best = byte;
                lo = mid + 1;
            } else {
                hi = mid - 1;
            }
        }
        let _ = mirror.set_text_content(Some(""));
        Some(best)
    }

    /// Replay the edit made at the primary caret at every extra caret.
    fn apply_extra_on_input(&self, pane: usize, editor: &HtmlTextAreaElement) {
        let old = self.prev_values.borrow()[pane].clone();
        let new = editor.value();
        if old == new {
            return;
        }
        let extras = self.extra_cursors.borrow()[pane].clone();
        if extras.is_empty() {
            return;
        }

        let max_p = old.len().min(new.len());
        let mut p = 0;
        {
            let ob = old.as_bytes();
            let nb = new.as_bytes();
            while p < max_p && ob[p] == nb[p] {
                p += 1;
            }
        }
        while p > 0 && !(old.is_char_boundary(p) && new.is_char_boundary(p)) {
            p -= 1;
        }
        let mut s = 0;
        {
            let ob = old.as_bytes();
            let nb = new.as_bytes();
            let limit = max_p - p;
            while s < limit && ob[old.len() - 1 - s] == nb[new.len() - 1 - s] {
                s += 1;
            }
        }
        while s > 0
            && !(old.is_char_boundary(old.len() - s) && new.is_char_boundary(new.len() - s))
        {
            s -= 1;
        }

        let removed = &old[p..old.len() - s];
        let inserted = &new[p..new.len() - s];
        if removed.is_empty() && inserted.is_empty() {
            return;
        }
        let removed_len = removed.len();
        let inserted_len = inserted.len();
        let delta = inserted_len as isize - removed_len as isize;
        let removed_chars = removed.chars().count();
        let forward = self.last_delete_forward.get();

        let mut edits: Vec<TextEdit> = Vec::new();
        let mut anchors: Vec<usize> = Vec::with_capacity(extras.len());
        let mut own_insert: Vec<Option<usize>> = Vec::with_capacity(extras.len());

        for &c in &extras {
            if c < p {
                // The caret sits before the primary edit: replay the edit there
                // without any shift from the primary change.
                if !inserted.is_empty() && removed.is_empty() {
                    edits.push(TextEdit::Insert {
                        pos: c,
                        len: inserted_len,
                    });
                    anchors.push(c + inserted_len);
                    own_insert.push(Some(edits.len() - 1));
                } else if inserted.is_empty() && !removed.is_empty() {
                    if forward {
                        let end = advance_chars(&new, c, removed_chars);
                        edits.push(TextEdit::Delete { start: c, end });
                        anchors.push(c);
                    } else {
                        let start = retreat_chars(&new, c, removed_chars);
                        edits.push(TextEdit::Delete { start, end: c });
                        anchors.push(start);
                    }
                    own_insert.push(None);
                } else if !inserted.is_empty() {
                    edits.push(TextEdit::Insert {
                        pos: c,
                        len: inserted_len,
                    });
                    anchors.push(c + inserted_len);
                    own_insert.push(Some(edits.len() - 1));
                } else {
                    anchors.push(c);
                    own_insert.push(None);
                }
            } else if c == p {
                anchors.push(p + inserted_len);
                own_insert.push(None);
            } else if c < p + removed_len {
                anchors.push(p + inserted_len);
                own_insert.push(None);
            } else {
                let cn = (c as isize + delta) as usize;
                if !inserted.is_empty() && removed.is_empty() {
                    edits.push(TextEdit::Insert {
                        pos: cn,
                        len: inserted_len,
                    });
                    anchors.push(cn + inserted_len);
                    own_insert.push(Some(edits.len() - 1));
                } else if inserted.is_empty() && !removed.is_empty() {
                    if forward {
                        let end = advance_chars(&new, cn, removed_chars);
                        edits.push(TextEdit::Delete {
                            start: cn,
                            end,
                        });
                        anchors.push(cn);
                    } else {
                        let start = retreat_chars(&new, cn, removed_chars);
                        edits.push(TextEdit::Delete {
                            start,
                            end: cn,
                        });
                        anchors.push(start);
                    }
                    own_insert.push(None);
                } else if !inserted.is_empty() {
                    edits.push(TextEdit::Insert {
                        pos: cn,
                        len: inserted_len,
                    });
                    anchors.push(cn + inserted_len);
                    own_insert.push(Some(edits.len() - 1));
                } else {
                    anchors.push(cn);
                    own_insert.push(None);
                }
            }
        }

        let mut final_cursors = Vec::with_capacity(extras.len());
        for (index, &anchor) in anchors.iter().enumerate() {
            let mut cursor = anchor as isize;
            for (edit_index, edit) in edits.iter().enumerate() {
                match edit {
                    TextEdit::Insert { pos, len, .. } => {
                        if own_insert[index] != Some(edit_index) && *pos < anchor {
                            cursor += *len as isize;
                        }
                    }
                    TextEdit::Delete { start, end, .. } => {
                        if *end <= anchor && *start < *end {
                            cursor -= (*end - *start) as isize;
                        }
                    }
                }
            }
            final_cursors.push(cursor.max(0) as usize);
        }

        let primary_utf16 = editor.selection_start().ok().flatten().unwrap_or(0) as usize;
        let primary_byte = util::utf16_to_byte_index(&new, primary_utf16);
        let mut primary_shift: isize = 0;
        for edit in &edits {
            match edit {
                TextEdit::Insert { pos, len, .. } => {
                    if *pos < primary_byte {
                        primary_shift += *len as isize;
                    }
                }
                TextEdit::Delete { start, end, .. } => {
                    if *end <= primary_byte && *start < *end {
                        primary_shift -= (*end - *start) as isize;
                    }
                }
            }
        }
        let final_primary = (primary_byte as isize + primary_shift).max(0) as usize;

        if !edits.is_empty() {
            let mut text = new.clone();
            let mut sorted: Vec<&TextEdit> = edits.iter().collect();
            sorted.sort_by(|a, b| b.start().cmp(&a.start()));
            for edit in sorted {
                match edit {
                    TextEdit::Insert { pos, .. } => text.insert_str(*pos, inserted),
                    TextEdit::Delete { start, end, .. } => text.replace_range(*start..*end, ""),
                }
            }
            if text != new {
                editor.set_value(&text);
                let caret = util::byte_to_utf16_index(&text, final_primary.min(text.len()));
                let _ = editor.set_selection_range(caret as u32, caret as u32);
            }
            final_cursors.retain(|c| *c <= text.len());
            final_cursors.sort_unstable();
            final_cursors.dedup();
            self.extra_cursors.borrow_mut()[pane] = final_cursors;
        }
    }

    /// Enter with extra carets: continue the list at every caret at once.
    fn multi_enter(&self, editor: &HtmlTextAreaElement, pane: usize) -> bool {
        let extras = self.extra_cursors.borrow()[pane].clone();
        if extras.is_empty() {
            return false;
        }
        let value = editor.value();
        let (start, end) = self.selection_bytes(editor, &value);
        if start != end {
            return false;
        }
        let mut positions: Vec<usize> = extras.clone();
        positions.push(start);
        positions.sort_unstable();
        positions.dedup();
        let mut insertions: Vec<String> = Vec::with_capacity(positions.len());
        for &pos in &positions {
            let (line_start, line_end) = line_bounds(&value, pos);
            let line = &value[line_start..line_end];
            let insertion = if let Some(parsed) = edit::parse_list_line(line) {
                let content = &line[parsed.content_start..];
                let (task, text) = edit::split_task(content);
                if text.trim().is_empty() {
                    if pos == start {
                        // Enter on an empty item finishes the list for the primary caret.
                        self.clear_extra_cursors(pane);
                        return false;
                    }
                    "\n".to_string()
                } else {
                    let marker = edit::next_marker(parsed.kind);
                    let task_marker = if task {
                        edit::next_task_marker(content)
                    } else {
                        ""
                    };
                    format!("\n{}{}{}", &line[..parsed.indent], marker, task_marker)
                }
            } else {
                "\n".to_string()
            };
            insertions.push(insertion);
        }

        let mut next = value.clone();
        for (pos, insertion) in positions.iter().zip(insertions.iter()).rev() {
            next.insert_str(*pos, insertion);
        }
        let mut cumulative = Vec::with_capacity(positions.len());
        let mut total = 0usize;
        for insertion in &insertions {
            total += insertion.len();
            cumulative.push(total);
        }
        let final_caret = |target: usize| -> usize {
            let index = positions
                .iter()
                .position(|pos| *pos == target)
                .unwrap_or(0);
            positions[index] + cumulative[index]
        };
        let primary_byte = final_caret(start);
        let caret = util::byte_to_utf16_index(&next, primary_byte);
        editor.set_value(&next);
        let _ = editor.set_selection_range(caret as u32, caret as u32);
        {
            let mut all = self.extra_cursors.borrow_mut();
            all[pane] = extras.iter().map(|pos| final_caret(*pos)).collect();
        }
        self.handle_input(pane);
        true
    }

    fn insert_two_spaces(&self, editor: &HtmlTextAreaElement, pane: usize) {
        let value = editor.value();
        let start = editor.selection_start().ok().flatten().unwrap_or(0) as usize;
        let end = editor
            .selection_end()
            .ok()
            .flatten()
            .unwrap_or(start as u32) as usize;
        let (start, end) = if start <= end {
            (start, end)
        } else {
            (end, start)
        };
        let start_byte = util::utf16_to_byte_index(&value, start);
        let end_byte = util::utf16_to_byte_index(&value, end);
        let mut next = String::with_capacity(value.len() + 2);
        next.push_str(&value[..start_byte]);
        next.push_str("  ");
        next.push_str(&value[end_byte..]);
        editor.set_value(&next);
        let caret = (start + 2) as u32;
        let _ = editor.set_selection_range(caret, caret);
        self.handle_input(pane);
    }

    /// Continue a Markdown list when Enter is pressed.
    /// Returning `false` lets the browser insert a normal newline.
    fn continue_list(&self, editor: &HtmlTextAreaElement, pane: usize) -> bool {
        let value = editor.value();
        let (start, end) = self.selection_bytes(editor, &value);
        let (line_start, line_end) = line_bounds(&value, start);
        let line = &value[line_start..line_end];
        let Some(parsed) = edit::parse_list_line(line) else {
            return false;
        };

        let content = &line[parsed.content_start..];
        let (task, text) = edit::split_task(content);
        let empty = text.trim().is_empty();

        let (next, caret_byte) = if empty && start == end {
            // Enter on an empty item finishes the list: drop the marker and
            // leave a plain empty line.
            let mut next = String::with_capacity(value.len());
            next.push_str(&value[..line_start]);
            next.push_str(&value[line_end..]);
            (next, line_start)
        } else {
            let indent = &line[..parsed.indent];
            let marker = edit::next_marker(parsed.kind);
            let task_marker = if task { edit::next_task_marker(content) } else { "" };
            let inserted = format!("\n{indent}{marker}{task_marker}");
            let mut next = String::with_capacity(value.len() + inserted.len());
            next.push_str(&value[..start]);
            next.push_str(&inserted);
            next.push_str(&value[end..]);
            (next, start + inserted.len())
        };

        self.set_editor_value(editor, pane, &next, caret_byte);
        true
    }

    /// Tab inside a list item nests it one level. Returns `false` for ordinary
    /// text so the caller can keep the old two-spaces behaviour.
    fn indent_list_item(&self, editor: &HtmlTextAreaElement, pane: usize) -> bool {
        let value = editor.value();
        let (start, end) = self.selection_bytes(editor, &value);
        if start != end {
            return false;
        }
        let (line_start, line_end) = line_bounds(&value, start);
        let line = &value[line_start..line_end];
        let Some(parsed) = edit::parse_list_line(line) else {
            return false;
        };

        let width = parsed.marker_width().max(2);
        let padding = " ".repeat(width);
        let mut next = String::with_capacity(value.len() + width);
        next.push_str(&value[..line_start]);
        next.push_str(&padding);
        next.push_str(&value[line_start..]);
        self.set_editor_value(editor, pane, &next, start + width);
        true
    }

    /// Shift+Tab pulls a list item one level back out.
    fn outdent_list_item(&self, editor: &HtmlTextAreaElement, pane: usize) -> bool {
        let value = editor.value();
        let (start, end) = self.selection_bytes(editor, &value);
        if start != end {
            return false;
        }
        let (line_start, line_end) = line_bounds(&value, start);
        let line = &value[line_start..line_end];
        let Some(parsed) = edit::parse_list_line(line) else {
            return false;
        };
        if parsed.indent == 0 {
            return true;
        }

        let remove = parsed.indent.min(parsed.marker_width().max(2));
        let mut next = String::with_capacity(value.len());
        next.push_str(&value[..line_start]);
        next.push_str(&value[line_start + remove..]);
        self.set_editor_value(editor, pane, &next, start.saturating_sub(remove));
        true
    }

    fn selection_bytes(&self, editor: &HtmlTextAreaElement, value: &str) -> (usize, usize) {
        let start = editor.selection_start().ok().flatten().unwrap_or(0) as usize;
        let end = editor
            .selection_end()
            .ok()
            .flatten()
            .unwrap_or(start as u32) as usize;
        let (start, end) = if start <= end { (start, end) } else { (end, start) };
        (
            util::utf16_to_byte_index(value, start),
            util::utf16_to_byte_index(value, end),
        )
    }

    fn set_editor_value(
        &self,
        editor: &HtmlTextAreaElement,
        pane: usize,
        value: &str,
        caret_byte: usize,
    ) {
        self.clear_extra_cursors(pane);
        editor.set_value(value);
        let caret = util::byte_to_utf16_index(value, caret_byte);
        let _ = editor.set_selection_range(caret as u32, caret as u32);
        self.handle_input(pane);
    }

    fn handle_input(&self, pane: usize) {
        let Some(editor) = self.editors.get(pane) else {
            return;
        };
        let body = editor.value();
        let now = self.now();
        if let Some(slot) = self.prev_values.borrow_mut().get_mut(pane) {
            *slot = body.clone();
        }
        self.update_cursors(pane);

        let info = {
            let mut state = self.state.borrow_mut();
            let preview_on = state.session.preview;
            let id = match state.session.pane_note(pane) {
                Some(id) => id.to_string(),
                None => return,
            };
            let Some(note) = state.notes.iter_mut().find(|note| note.id == id) else {
                return;
            };
            if note.body == body {
                return;
            }
            let preview = if preview_on {
                Some(markdown::render_with_images(&body, &self.images.borrow()))
            } else {
                None
            };
            note.body = body;
            note.updated_at = now;
            (
                note.id.clone(),
                note.title(),
                note.counts_label(),
                note.list_meta(),
                preview,
            )
        };

        let (id, title, counts, list_meta, preview) = info;
        if let Some(node) = self.pane_counts.get(pane) {
            node.set_text_content(Some(&counts));
        }
        if let (Some(node), Some(html)) = (self.previews.get(pane), preview) {
            node.set_inner_html(&html);
        }
        self.update_list_item(&id, &title, &list_meta);
        self.update_document_title();
        self.set_status("сохраняю…", "is-saving");
        self.schedule_save();
    }

    /// Flip the n-th `- [ ]` / `- [x]` item of the note bound to `pane`.
    fn toggle_task(&self, pane: usize, index: usize) {
        let info = {
            let mut state = self.state.borrow_mut();
            let preview_on = state.session.preview;
            let Some(id) = state.session.pane_note(pane).map(str::to_string) else {
                return;
            };
            let Some(note) = state.notes.iter_mut().find(|note| note.id == id) else {
                return;
            };

            let mut lines: Vec<String> = note.body.split('\n').map(str::to_string).collect();
            let mut seen = 0usize;
            let mut flipped = false;
            for line in lines.iter_mut() {
                let Some(marker) = task_marker(line) else {
                    continue;
                };
                if seen == index {
                    let checked = matches!(line.as_bytes().get(marker + 1), Some(b'x') | Some(b'X'));
                    let replacement = if checked { " " } else { "x" };
                    line.replace_range(marker + 1..marker + 2, replacement);
                    flipped = true;
                    break;
                }
                seen += 1;
            }
            if !flipped {
                return;
            }

            note.body = lines.join("\n");
            note.updated_at = self.now();
            let body = note.body.clone();
            let preview = if preview_on {
                Some(markdown::render_with_images(&body, &self.images.borrow()))
            } else {
                None
            };
            (
                note.id.clone(),
                body,
                note.title(),
                note.counts_label(),
                note.list_meta(),
                preview,
            )
        };

        let (id, body, title, counts, list_meta, preview) = info;
        self.clear_extra_cursors(pane);
        if let Some(editor) = self.editors.get(pane) {
            if editor.value() != body {
                editor.set_value(&body);
            }
        }
        if let Some(slot) = self.prev_values.borrow_mut().get_mut(pane) {
            *slot = body.clone();
        }
        if let Some(node) = self.pane_counts.get(pane) {
            node.set_text_content(Some(&counts));
        }
        if let (Some(node), Some(html)) = (self.previews.get(pane), preview) {
            node.set_inner_html(&html);
        }
        self.update_list_item(&id, &title, &list_meta);
        self.queue_save();
    }

    fn queue_save(&self) {
        self.set_status("сохраняю…", "is-saving");
        self.schedule_save();
    }

    fn schedule_save(&self) {
        self.clear_timeout(&self.save_timer);
        self.save_due_at.set(self.now() + f64::from(SAVE_DELAY_MS));
        let callbacks = self.save_callback.borrow();
        let Some(callback) = callbacks.as_ref() else {
            return;
        };
        match self
            .window
            .set_timeout_with_callback_and_timeout_and_arguments_0(
                callback.as_ref().unchecked_ref(),
                SAVE_DELAY_MS,
            ) {
            Ok(handle) => self.save_timer.set(Some(handle)),
            Err(_) => self.set_status("ошибка", "is-error"),
        }
    }

    fn on_save_timer(&self) {
        self.save_timer.set(None);
        let due = self.save_due_at.get();
        if due <= 0.0 || self.now() < due {
            return;
        }
        self.save_due_at.set(0.0);
        self.save_now();
    }

    fn save_now(&self) {
        self.clear_timeout(&self.save_timer);
        self.save_due_at.set(0.0);
        let result = {
            let state = self.state.borrow();
            storage::write_state(&state)
        };
        match result {
            Ok(()) => self.flash("сохранено", "is-saved", 1600),
            Err(_) => self.flash("не сохранилось: заполнено хранилище", "is-error", 2600),
        }
    }

    fn save_quiet(&self) {
        let result = {
            let state = self.state.borrow();
            storage::write_state(&state)
        };
        if result.is_err() && self.save_state.text_content().as_deref() != Some("без сохранения")
        {
            self.set_status("ошибка", "is-error");
        }
    }

    fn persist_quiet(&self) {
        let _ = {
            let state = self.state.borrow();
            storage::write_state(&state)
        };
    }

    fn flash(&self, text: &str, class: &str, ms: i32) {
        self.set_status(text, class);
        self.status_due_at.set(self.now() + f64::from(ms));
        let callbacks = self.status_callback.borrow();
        let Some(callback) = callbacks.as_ref() else {
            return;
        };
        match self
            .window
            .set_timeout_with_callback_and_timeout_and_arguments_0(
                callback.as_ref().unchecked_ref(),
                ms,
            ) {
            Ok(handle) => self.status_timer.set(Some(handle)),
            Err(_) => {}
        }
    }

    fn on_status_timer(&self) {
        self.status_timer.set(None);
        let due = self.status_due_at.get();
        if due <= 0.0 || self.now() < due {
            return;
        }
        self.status_due_at.set(0.0);
        self.set_status("локально", "");
    }

    fn set_status(&self, text: &str, class: &str) {
        self.clear_timeout(&self.status_timer);
        self.status_due_at.set(0.0);
        self.save_state.set_text_content(Some(text));
        for name in ["is-saving", "is-saved", "is-error"] {
            set_class(&self.save_state, name, false);
        }
        if !class.is_empty() {
            set_class(&self.save_state, class, true);
        }
    }

    fn clear_timeout(&self, cell: &Cell<Option<i32>>) {
        if let Some(handle) = cell.take() {
            self.window.clear_timeout_with_handle(handle);
        }
    }

    fn create_note(&self) {
        {
            let mut state = self.state.borrow_mut();
            let note = Note::empty();
            let id = note.id.clone();
            state.notes.insert(0, note);
            let pane = if state.session.split {
                state.session.active_pane.min(1)
            } else {
                0
            };
            if pane == 1 {
                state.session.secondary = Some(id);
            } else {
                state.session.active = Some(id);
            }
            normalize(&mut state);
        }
        self.save_now();
        self.render_all();
        let _ = self.list.set_scroll_top(0);
        if self.is_narrow() {
            self.set_sidebar(false, false);
        }
        self.focus_if_wide();
    }

    fn open_import_dialog(&self) {
        if self.import_reader.borrow().is_some() {
            return;
        }
        self.import_input.set_value("");
        let _ = self.import_input.click();
    }

    fn on_import_change(&self, _event: Event) {
        if self.import_reader.borrow().is_some() {
            return;
        }
        let Some(file) = self.import_input.files().and_then(|files| files.get(0)) else {
            return;
        };
        let filename = file.name();
        let Ok(reader) = FileReader::new() else {
            self.set_status("ошибка импорта", "is-error");
            return;
        };
        let weak = self.self_ref.borrow().clone();

        let load_reader = reader.clone();
        let load_name = filename.clone();
        let load_weak = weak.clone();
        let onload = Closure::<dyn FnMut(Event)>::new(move |_event: Event| {
            let text = load_reader
                .result()
                .ok()
                .and_then(|value| value.as_string());
            if let Some(this) = load_weak.upgrade() {
                this.finish_import(&load_name, text);
            }
        });
        reader.set_onload(Some(onload.as_ref().unchecked_ref()));
        self.closures.borrow_mut().push(onload);

        let error_weak = weak;
        let onerror = Closure::<dyn FnMut(Event)>::new(move |_event: Event| {
            if let Some(this) = error_weak.upgrade() {
                this.finish_import("", None);
            }
        });
        reader.set_onerror(Some(onerror.as_ref().unchecked_ref()));
        self.closures.borrow_mut().push(onerror);

        self.import_reader.borrow_mut().replace(reader.clone());
        self.set_status("импортирую…", "is-saving");
        if reader.read_as_text(&file).is_err() {
            self.import_reader.borrow_mut().take();
            self.set_status("ошибка импорта", "is-error");
            return;
        }
        self.import_input.set_value("");
    }

    fn finish_import(&self, filename: &str, text: Option<String>) {
        if self.import_reader.borrow().is_none() {
            return;
        }
        self.import_reader.borrow_mut().take();
        self.import_input.set_value("");
        let Some(raw) = text else {
            self.set_status("ошибка импорта", "is-error");
            return;
        };
        let body = raw.strip_prefix('\u{feff}').unwrap_or(&raw).to_string();
        let body = self.adopt_images(body);
        self.clear_timeout(&self.save_timer);
        self.save_due_at.set(0.0);

        let saved = {
            let mut state = self.state.borrow_mut();
            let note = Note::from_body(body);
            let id = note.id.clone();
            state.notes.insert(0, note);
            let pane = if state.session.split {
                state.session.active_pane.min(1)
            } else {
                0
            };
            if pane == 1 {
                state.session.secondary = Some(id);
            } else {
                state.session.active = Some(id);
            }
            normalize(&mut state);
            storage::write_state(&state).is_ok()
        };

        self.render_all();
        let _ = self.list.set_scroll_top(0);
        if self.is_narrow() {
            self.set_sidebar(false, false);
        }
        self.focus_if_wide();
        if saved {
            self.flash(
                &format!("импортировано: {}", short_filename(filename)),
                "is-saved",
                2200,
            );
        } else {
            self.set_status("ошибка", "is-error");
        }
    }

    fn open_image_dialog(&self) {
        self.image_input.set_value("");
        let _ = self.image_input.click();
    }

    fn on_image_change(&self, _event: Event) {
        if self.image_reader.borrow().is_some() {
            return;
        }
        let Some(file) = self.image_input.files().and_then(|files| files.get(0)) else {
            return;
        };
        self.image_input.set_value("");
        self.load_image_file(file);
    }

    /// Read a picked or pasted file and hand the data URL to the pipeline.
    fn load_image_file(&self, file: File) {
        let name = file.name();
        let mime = file.type_();
        if !is_image_file(&file) {
            self.set_status("это не изображение", "is-error");
            return;
        }
        if file.size() > 12_000_000.0 {
            self.set_status("файл больше 12 МБ", "is-error");
            return;
        }
        let Ok(reader) = FileReader::new() else {
            self.set_status("не удалось прочитать файл", "is-error");
            return;
        };
        let read = reader.clone();
        let weak = self.self_ref.borrow().clone();
        let onload = Closure::<dyn FnMut(Event)>::new(move |_event: Event| {
            let data = read.result().ok().and_then(|value| value.as_string());
            if let Some(app) = weak.upgrade() {
                app.image_reader.borrow_mut().take();
                match data {
                    Some(url) => app.prepare_image(&url, &name, &mime),
                    None => app.set_status("не удалось прочитать изображение", "is-error"),
                }
            }
        });
        reader.set_onload(Some(onload.as_ref().unchecked_ref()));
        self.closures.borrow_mut().push(onload);

        let error_weak = self.self_ref.borrow().clone();
        let onerror = Closure::<dyn FnMut(Event)>::new(move |_event: Event| {
            if let Some(app) = error_weak.upgrade() {
                app.image_reader.borrow_mut().take();
                app.set_status("не удалось прочитать изображение", "is-error");
            }
        });
        reader.set_onerror(Some(onerror.as_ref().unchecked_ref()));
        self.closures.borrow_mut().push(onerror);

        self.image_reader.borrow_mut().replace(reader.clone());
        self.set_status("готовлю изображение…", "is-saving");
        if reader.read_as_data_url(&file).is_err() {
            self.image_reader.borrow_mut().take();
            self.set_status("не удалось прочитать изображение", "is-error");
        }
    }

    /// Shrink big photos through a canvas; vector and animated images are
    /// inserted untouched so they do not lose quality or motion.
    fn prepare_image(&self, url: &str, name: &str, mime: &str) {
        if mime == "image/gif" || mime == "image/svg+xml" {
            self.insert_image(url, name);
            return;
        }
        let Ok(image) = HtmlImageElement::new() else {
            self.insert_image(url, name);
            return;
        };
        let canvas = self
            .document
            .create_element("canvas")
            .ok()
            .and_then(|node| node.dyn_into::<HtmlCanvasElement>().ok());

        let source = image.clone();
        let fallback = url.to_string();
        let name_owned = name.to_string();
        let weak = self.self_ref.borrow().clone();
        let onload = Closure::<dyn FnMut(Event)>::new(move |_event: Event| {
            let Some(app) = weak.upgrade() else {
                return;
            };
            let width = f64::from(source.natural_width().max(1));
            let height = f64::from(source.natural_height().max(1));
            let scale = (f64::from(MAX_IMAGE_SIDE) / width.max(height)).min(1.0);
            let target_w = (width * scale).round().max(1.0);
            let target_h = (height * scale).round().max(1.0);

            let Some(canvas) = canvas.as_ref() else {
                app.insert_image(&fallback, &name_owned);
                return;
            };
            canvas.set_width(target_w as u32);
            canvas.set_height(target_h as u32);
            let context = canvas
                .get_context("2d")
                .ok()
                .flatten()
                .and_then(|value| value.dyn_into::<CanvasRenderingContext2d>().ok());
            let Some(context) = context else {
                app.insert_image(&fallback, &name_owned);
                return;
            };
            let _ = context.draw_image_with_html_image_element_and_dw_and_dh(
                &source, 0.0, 0.0, target_w, target_h,
            );
            let compressed = canvas
                .to_data_url_with_type_and_encoder_options(
                    "image/webp",
                    &wasm_bindgen::JsValue::from_f64(0.82),
                )
                .ok();
            match compressed {
                Some(data)
                    if data.starts_with("data:image") && data.len() < fallback.len() =>
                {
                    app.insert_image(&data, &name_owned);
                }
                _ => app.insert_image(&fallback, &name_owned),
            }
        });
        image.set_onload(Some(onload.as_ref().unchecked_ref()));
        self.closures.borrow_mut().push(onload);

        let error_weak = self.self_ref.borrow().clone();
        let error_url = url.to_string();
        let error_name = name.to_string();
        let onerror = Closure::<dyn FnMut(Event)>::new(move |_event: Event| {
            if let Some(app) = error_weak.upgrade() {
                app.insert_image(&error_url, &error_name);
            }
        });
        image.set_onerror(Some(onerror.as_ref().unchecked_ref()));
        self.closures.borrow_mut().push(onerror);

        image.set_src(url);
    }

    /// Put `![alt](img-…)` into the active editor at the caret.
    fn insert_image(&self, url: &str, filename: &str) {
        if !url.starts_with("data:image") {
            self.set_status("не удалось вставить изображение", "is-error");
            return;
        }
        if url.len() > MAX_IMAGE_CHARS {
            self.set_status("изображение слишком большое — сохраните его меньше", "is-error");
            return;
        }
        let Some(image_id) = self.store_image(url) else {
            return;
        };
        let pane = {
            let state = self.state.borrow();
            if state.session.split {
                state.session.active_pane.min(1)
            } else {
                0
            }
        };
        let Some(editor) = self.editors.get(pane) else {
            return;
        };
        self.clear_extra_cursors(pane);
        let value = editor.value();
        let start = editor.selection_start().ok().flatten().unwrap_or(0) as usize;
        let end = editor
            .selection_end()
            .ok()
            .flatten()
            .unwrap_or(start as u32) as usize;
        let (start, end) = if start <= end {
            (start, end)
        } else {
            (end, start)
        };
        let start_byte = util::utf16_to_byte_index(&value, start);
        let end_byte = util::utf16_to_byte_index(&value, end);
        let before = &value[..start_byte];
        let after = &value[end_byte..];

        let marker = format!("![{}]({})", image_alt(filename), image_id);
        let prefix = if before.is_empty() || before.ends_with("\n\n") {
            ""
        } else if before.ends_with('\n') {
            "\n"
        } else {
            "\n\n"
        };
        let suffix = if after.is_empty() || after.starts_with("\n\n") {
            ""
        } else if after.starts_with('\n') {
            "\n"
        } else {
            "\n\n"
        };

        let next = format!("{before}{prefix}{marker}{suffix}{after}");
        editor.set_value(&next);
        let caret = start_byte + prefix.len() + marker.len() + suffix.len();
        let caret = util::byte_to_utf16_index(&next, caret);
        let _ = editor.set_selection_range(caret as u32, caret as u32);
        self.handle_input(pane);
        let _ = editor.focus();
        self.render_list();
        self.flash("изображение вставлено", "is-saved", 1800);
    }

    /// Empty the picture cache. Note links stay in the text but stop resolving.
    fn clear_images(&self) {
        let count = self.images.borrow().len();
        if count == 0 {
            self.flash("кеш уже пуст", "is-saved", 1400);
            return;
        }
        let message = format!(
            "Очистить кеш картинок? {} {} удалятся, ссылки в заметках перестанут показывать изображения.",
            count,
            plural(count, "картинка", "картинки", "картинок")
        );
        if !self.window.confirm_with_message(&message).unwrap_or(false) {
            return;
        }
        self.images.borrow_mut().clear();
        let _ = {
            let images = self.images.borrow();
            storage::write_images(&images)
        };
        self.render_panes();
        self.render_list();
        self.flash("кеш очищен", "is-saved", 1600);
    }

    /// Save image data apart from the note text and return its short id.
    fn store_image(&self, data: &str) -> Option<String> {
        if let Some((id, _)) = self
            .images
            .borrow()
            .iter()
            .find(|(_, value)| value.as_str() == data)
        {
            return Some(id.clone());
        }
        let total: usize = self.images.borrow().values().map(String::len).sum();
        if total + data.len() > MAX_IMAGE_STORE {
            self.set_status("изображение не помещается: хранилище почти полное", "is-error");
            return None;
        }
        let id = util::image_id();
        self.images
            .borrow_mut()
            .insert(id.clone(), data.to_string());
        let write = {
            let images = self.images.borrow();
            storage::write_images(&images)
        };
        if write.is_err() {
            self.images.borrow_mut().remove(&id);
            self.set_status("не удалось сохранить изображение", "is-error");
            return None;
        }
        Some(id)
    }

    /// Replace data URLs in an imported note with short ids when possible.
    fn adopt_images(&self, body: String) -> String {
        if !body.contains("](data:image/") {
            return body;
        }
        let before: Vec<String> = self.images.borrow().keys().cloned().collect();
        let tokenized = {
            let mut images = self.images.borrow_mut();
            rewrite_data_urls(&body, &mut images)
        };
        let write = {
            let images = self.images.borrow();
            storage::write_images(&images)
        };
        if write.is_ok() {
            return tokenized;
        }
        let mut images = self.images.borrow_mut();
        let restored = expand_image_tokens(&tokenized, &images);
        let added: Vec<String> = images
            .keys()
            .filter(|id| !before.contains(id))
            .cloned()
            .collect();
        for id in added {
            images.remove(&id);
        }
        drop(images);
        self.set_status("изображения останутся в тексте: нет места", "is-error");
        restored
    }

    /// Move data URLs from notes saved by older versions into the image store.
    fn adopt_stored_images(&self) {
        let has_data = {
            let state = self.state.borrow();
            state.notes.iter().any(|note| note.body.contains("](data:image/"))
        };
        if !has_data {
            return;
        }
        let before: Vec<String> = self.images.borrow().keys().cloned().collect();
        {
            let mut state = self.state.borrow_mut();
            let mut images = self.images.borrow_mut();
            for note in &mut state.notes {
                if note.body.contains("](data:image/") {
                    note.body = rewrite_data_urls(&note.body, &mut images);
                }
            }
        }
        let written = {
            let state = self.state.borrow();
            let images = self.images.borrow();
            storage::write_state(&state).is_ok() && storage::write_images(&images).is_ok()
        };
        if written {
            return;
        }
        let mut state = self.state.borrow_mut();
        let mut images = self.images.borrow_mut();
        for note in &mut state.notes {
            note.body = expand_image_tokens(&note.body, &images);
        }
        let added: Vec<String> = images
            .keys()
            .filter(|id| !before.contains(id))
            .cloned()
            .collect();
        for id in added {
            images.remove(&id);
        }
        let _ = storage::write_state(&state);
        let _ = storage::write_images(&images);
    }

    /// Drop images that no note references any more.
    fn gc_images(&self) {
        let mut referenced = std::collections::HashSet::new();
        {
            let state = self.state.borrow();
            for note in &state.notes {
                collect_image_ids(&note.body, &mut referenced);
            }
        }
        let mut images = self.images.borrow_mut();
        let before = images.len();
        images.retain(|id, _| referenced.contains(id));
        if images.len() != before {
            let _ = storage::write_images(&images);
        }
    }

    fn on_paste(&self, event: Event) {
        let Some(clipboard) = event.clone().dyn_into::<ClipboardEvent>().ok() else {
            return;
        };
        let Some(data) = clipboard.clipboard_data() else {
            return;
        };
        let Some(file) = first_image_file(&data) else {
            return;
        };
        event.prevent_default();
        self.load_image_file(file);
    }

    fn on_file_drag_over(&self, event: Event) {
        let Some(drag) = event.clone().dyn_into::<DragEvent>().ok() else {
            return;
        };
        let Some(data) = drag.data_transfer() else {
            return;
        };
        if data.files().map(|files| files.length() > 0).unwrap_or(false) {
            drag.prevent_default();
            let _ = data.set_drop_effect("copy");
        }
    }

    fn on_file_drop(&self, event: Event) {
        let Some(drag) = event.clone().dyn_into::<DragEvent>().ok() else {
            return;
        };
        let Some(data) = drag.data_transfer() else {
            return;
        };
        let Some(file) = first_image_file(&data) else {
            return;
        };
        drag.prevent_default();
        self.load_image_file(file);
    }

    fn open_note(&self, id: &str, pane: Option<usize>, focus: bool) {
        let target_pane = {
            let state = self.state.borrow();
            match pane {
                Some(pane) => pane.min(1),
                None => {
                    if state.session.split {
                        state.session.active_pane.min(1)
                    } else {
                        0
                    }
                }
            }
        };
        let exists = {
            let state = self.state.borrow();
            state.notes.iter().any(|note| note.id == id)
        };
        if !exists {
            return;
        }

        {
            let mut state = self.state.borrow_mut();
            if !state.session.split {
                state.session.active = Some(id.to_string());
                state.session.active_pane = 0;
            } else if target_pane == 0 {
                if state.session.active.as_deref() != Some(id) {
                    if state.session.secondary.as_deref() == Some(id) {
                        let previous = state.session.active.clone();
                        state.session.active = Some(id.to_string());
                        state.session.secondary = previous;
                    } else {
                        state.session.active = Some(id.to_string());
                    }
                }
                state.session.active_pane = 0;
            } else {
                if state.session.secondary.as_deref() != Some(id) {
                    if state.session.active.as_deref() == Some(id) {
                        let previous = state.session.secondary.clone();
                        state.session.secondary = Some(id.to_string());
                        state.session.active = previous;
                    } else {
                        state.session.secondary = Some(id.to_string());
                    }
                }
                state.session.active_pane = 1;
            }
            normalize(&mut state);
        }

        self.save_quiet();
        if self.is_narrow() {
            self.set_sidebar(false, false);
        }
        self.render_all();
        if focus {
            self.focus_if_wide();
        }
    }

    fn split_note(&self, id: &str) {
        {
            let mut state = self.state.borrow_mut();
            if !state.notes.iter().any(|note| note.id == id) {
                return;
            }
            state.session.split = true;
            if state.session.active.as_deref() == Some(id) {
                let replacement = state
                    .session
                    .secondary
                    .clone()
                    .filter(|candidate| candidate != id)
                    .or_else(|| {
                        state
                            .notes
                            .iter()
                            .find(|note| note.id != id)
                            .map(|note| note.id.clone())
                    });
                match replacement {
                    Some(replacement) => state.session.active = Some(replacement),
                    None => {
                        let note = Note::empty();
                        let new_id = note.id.clone();
                        state.notes.push(note);
                        state.session.active = Some(new_id);
                    }
                }
                state.session.secondary = Some(id.to_string());
            } else {
                state.session.secondary = Some(id.to_string());
            }
            state.session.active_pane = 1;
            normalize(&mut state);
        }

        self.save_quiet();
        if self.is_narrow() {
            self.set_sidebar(false, false);
        }
        self.render_all();
        self.focus_if_wide();
    }

    fn begin_rename(&self, id: &str) {
        let title = {
            let state = self.state.borrow();
            match state.notes.iter().find(|note| note.id == id) {
                Some(note) => note.title_raw(),
                None => return,
            }
        };
        let selector = format!(".note-item[data-id=\"{id}\"]");
        let Ok(Some(item)) = self.list.query_selector(&selector) else {
            return;
        };
        if item
            .query_selector(".note-item__rename")
            .ok()
            .flatten()
            .is_some()
        {
            return;
        }

        set_class(&item, "is-renaming", true);
        item.set_inner_html("");
        let Ok(input) = self.el("input").dyn_into::<HtmlInputElement>() else {
            return;
        };
        input.set_class_name("note-item__rename");
        let _ = input.set_attribute("type", "text");
        let _ = input.set_attribute("data-rename-id", id);
        let _ = input.set_attribute("aria-label", "Название заметки");
        let _ = input.set_attribute("autocomplete", "off");
        let _ = input.set_attribute("spellcheck", "false");
        input.set_value(&title);
        let _ = item.append_child(&input);
        let _ = input.focus();
        let _ = input.select();
    }

    fn commit_rename(&self, input: &HtmlInputElement) {
        if input.has_attribute("data-rename-done") {
            return;
        }
        let _ = input.set_attribute("data-rename-done", "1");
        let id = input.get_attribute("data-rename-id").unwrap_or_default();
        if id.is_empty() {
            return;
        }
        let title = input.value();
        let title = title.trim();
        let changed = if title.is_empty() {
            false
        } else {
            let mut state = self.state.borrow_mut();
            match state.notes.iter_mut().find(|note| note.id == id) {
                Some(note) => {
                    if note.title_raw() == title {
                        false
                    } else {
                        note.rename(title);
                        true
                    }
                }
                None => false,
            }
        };
        if changed {
            self.save_now();
        }
        self.refresh_note_item(&id);
    }

    fn cancel_rename(&self, input: &HtmlInputElement) {
        if input.has_attribute("data-rename-done") {
            return;
        }
        let _ = input.set_attribute("data-rename-done", "1");
        if let Some(id) = input.get_attribute("data-rename-id") {
            self.refresh_note_item(&id);
        }
    }

    fn refresh_note_item(&self, id: &str) {
        let item = {
            let state = self.state.borrow();
            let Some(note) = state.notes.iter().find(|note| note.id == id) else {
                return;
            };
            self.build_note_item(note, &state.session)
        };
        let selector = format!(".note-item[data-id=\"{id}\"]");
        if let Ok(Some(old)) = self.list.query_selector(&selector) {
            if let Some(parent) = old.parent_element() {
                let _ = parent.replace_child(&item, &old);
            }
        }
        self.render_panes();
        self.update_document_title();
    }

    fn delete_note(&self, id: &str) {
        let title = {
            let state = self.state.borrow();
            match state.notes.iter().find(|note| note.id == id) {
                Some(note) => note.title(),
                None => return,
            }
        };
        let message = format!("Удалить заметку «{title}»? Это действие нельзя отменить.");
        if !self.window.confirm_with_message(&message).unwrap_or(false) {
            return;
        }

        {
            let mut state = self.state.borrow_mut();
            let was_active = state.session.active.as_deref() == Some(id);
            let was_secondary = state.session.secondary.as_deref() == Some(id);
            state.notes.retain(|note| note.id != id);

            if was_active {
                if state.session.split {
                    state.session.active = state.session.secondary.take();
                    state.session.split = false;
                } else {
                    state.session.active = None;
                }
                state.session.active_pane = 0;
            } else if was_secondary {
                state.session.secondary = None;
                state.session.split = false;
                state.session.active_pane = 0;
            }
            normalize(&mut state);
        }

        self.save_quiet();
        self.gc_images();
        self.render_all();
        self.focus_if_wide();
        self.flash("удалено", "is-saved", 1400);
    }

    fn clear_active(&self) {
        let is_empty = {
            let state = self.state.borrow();
            let pane = state.session.active_pane.min(1);
            state
                .session
                .pane_note(pane)
                .and_then(|id| state.notes.iter().find(|note| note.id == id))
                .map(|note| note.body.is_empty())
                .unwrap_or(true)
        };
        if is_empty {
            return;
        }
        if !self
            .window
            .confirm_with_message("Очистить заметку? Отменить это будет нельзя.")
            .unwrap_or(false)
        {
            return;
        }

        {
            let mut state = self.state.borrow_mut();
            let pane = state.session.active_pane.min(1);
            let id = state.session.pane_note(pane).map(str::to_string);
            if let Some(id) = id {
                let now = self.now();
                if let Some(note) = state.notes.iter_mut().find(|note| note.id == id) {
                    note.body.clear();
                    note.updated_at = now;
                }
            }
        }

        self.save_now();
        self.gc_images();
        self.render_all();
        self.focus_if_wide();
        self.flash("очищено", "is-saved", 1400);
    }

    fn export_active(&self) {
        let (body, title) = {
            let state = self.state.borrow();
            let pane = state.session.active_pane.min(1);
            match state
                .session
                .pane_note(pane)
                .and_then(|id| state.notes.iter().find(|note| note.id == id))
            {
                Some(note) => (
                    expand_image_tokens(&note.body, &self.images.borrow()),
                    note.title(),
                ),
                None => return,
            }
        };

        self.save_now();
        let filename = export_filename(&title);
        match self.download(&body, &filename) {
            Ok(()) => self.flash("экспорт", "is-saved", 1400),
            Err(_) => self.set_status("ошибка", "is-error"),
        }
    }

    fn download(&self, body: &str, filename: &str) -> Result<(), JsValue> {
        let parts = js_sys::Array::new();
        parts.push(&JsValue::from_str(body));
        let options = BlobPropertyBag::new();
        options.set_type("text/markdown;charset=utf-8");
        let blob = Blob::new_with_str_sequence_and_options(&parts, &options)?;
        let url = web_sys::Url::create_object_url_with_blob(&blob)?;

        let anchor = self
            .document
            .create_element("a")?
            .dyn_into::<HtmlAnchorElement>()
            .map_err(|_| JsValue::from_str("не удалось создать ссылку"))?;
        anchor.set_href(&url);
        anchor.set_download(filename);
        let body_el = self
            .document
            .body()
            .ok_or_else(|| JsValue::from_str("нет body"))?;
        body_el.append_child(&anchor)?;
        anchor.click();
        anchor.remove();

        let callback = Closure::once_into_js(move || {
            let _ = web_sys::Url::revoke_object_url(&url);
        });
        self.window
            .set_timeout_with_callback_and_timeout_and_arguments_0(
                callback.unchecked_ref::<js_sys::Function>(),
                1000,
            )?;
        Ok(())
    }

    fn toggle_preview(&self) {
        let on = {
            let mut state = self.state.borrow_mut();
            state.session.preview = !state.session.preview;
            state.session.preview
        };
        self.apply_preview(on);
        self.render_panes();
        self.save_quiet();
    }

    fn apply_preview(&self, on: bool) {
        let value = if on { "on" } else { "off" };
        let _ = self.shell.set_attribute("data-preview", value);
        let _ = self.panes_container.set_attribute("data-preview", value);
        let _ = self
            .preview_button
            .set_attribute("aria-pressed", if on { "true" } else { "false" });
        set_class(&self.preview_button, "is-on", on);
        let title = if on {
            "Скрыть markdown-просмотр"
        } else {
            "Показать markdown-просмотр"
        };
        let _ = self.preview_button.set_attribute("title", title);
        let _ = self.preview_button.set_attribute("aria-label", title);
    }

    fn toggle_split(&self) {
        let is_on = { self.state.borrow().session.split };
        if is_on {
            self.close_split();
            return;
        }
        {
            let mut state = self.state.borrow_mut();
            state.session.split = true;
            state.session.active_pane = 1;
            normalize(&mut state);
        }
        self.save_quiet();
        self.render_all();
        self.focus_if_wide();
    }

    /// Collapse the split back to the primary (left) note.
    fn close_split(&self) {
        {
            let mut state = self.state.borrow_mut();
            if !state.session.split {
                return;
            }
            state.session.secondary = None;
            state.session.split = false;
            state.session.active_pane = 0;
            normalize(&mut state);
        }
        self.save_quiet();
        self.render_all();
        self.focus_if_wide();
    }

    fn toggle_sidebar(&self) {
        let open = {
            let mut state = self.state.borrow_mut();
            state.session.sidebar = !state.session.sidebar;
            state.session.sidebar
        };
        self.apply_sidebar(open);
        self.save_quiet();
        if !open {
            self.focus_if_wide();
        }
    }

    fn set_sidebar(&self, open: bool, focus_editor: bool) {
        let changed = {
            let mut state = self.state.borrow_mut();
            if state.session.sidebar == open {
                false
            } else {
                state.session.sidebar = open;
                true
            }
        };
        if !changed {
            return;
        }
        self.apply_sidebar(open);
        self.save_quiet();
        if !open && focus_editor {
            self.focus_if_wide();
        }
    }

    fn apply_sidebar(&self, open: bool) {
        if !open {
            self.blur_sidebar_focus();
        }
        let _ = self
            .shell
            .set_attribute("data-sidebar", if open { "open" } else { "closed" });
        let _ = self
            .sidebar
            .set_attribute("aria-hidden", if open { "false" } else { "true" });
        if open {
            let _ = self.sidebar.remove_attribute("inert");
        } else {
            let _ = self.sidebar.set_attribute("inert", "");
        }
        let _ = self
            .sidebar_button
            .set_attribute("aria-pressed", if open { "true" } else { "false" });
        let label = if open {
            "Скрыть список заметок"
        } else {
            "Показать список заметок"
        };
        let _ = self.sidebar_button.set_attribute("aria-label", label);
        let title = if open {
            "Скрыть список (Ctrl+\\)"
        } else {
            "Показать список (Ctrl+\\)"
        };
        let _ = self.sidebar_button.set_attribute("title", title);
    }

    /// Do not leave keyboard focus inside an inert, translated-away sidebar.
    fn blur_sidebar_focus(&self) {
        let Some(active) = self.document.active_element() else {
            return;
        };
        if active.closest("#sidebar").ok().flatten().is_none() {
            return;
        }
        if let Ok(element) = active.dyn_into::<HtmlElement>() {
            let _ = element.blur();
        }
    }

    fn toggle_theme(&self) {
        let next = self.theme.get().next();
        self.theme.set(next);
        set_theme(&self.document, next);
        let _ = storage::write_theme(next);
        self.update_theme_button();
    }

    fn activate_pane(&self, pane: usize) {
        if pane > 1 {
            return;
        }
        let changed = {
            let mut state = self.state.borrow_mut();
            if !state.session.split && pane == 1 {
                return;
            }
            if state.session.active_pane == pane {
                false
            } else {
                state.session.active_pane = pane;
                true
            }
        };
        if changed {
            self.save_quiet();
            self.render_active_states();
        }
    }

    fn render_active_states(&self) {
        let (split, active_pane) = {
            let state = self.state.borrow();
            (state.session.split, state.session.active_pane.min(1))
        };
        for pane in 0..2 {
            let active = if split {
                pane == active_pane
            } else {
                pane == 0
            };
            set_class(&self.panes[pane], "is-active", active);
        }
        self.render_list();
        self.update_document_title();
    }

    fn render_all(&self) {
        let (sidebar, split, preview) = {
            let state = self.state.borrow();
            (
                state.session.sidebar,
                state.session.split,
                state.session.preview,
            )
        };
        let _ = self
            .shell
            .set_attribute("data-sidebar", if sidebar { "open" } else { "closed" });
        let _ = self
            .shell
            .set_attribute("data-split", if split { "on" } else { "off" });
        let _ = self
            .panes_container
            .set_attribute("data-split", if split { "on" } else { "off" });
        self.apply_sidebar(sidebar);
        self.apply_preview(preview);

        let _ = self
            .split_button
            .set_attribute("aria-pressed", if split { "true" } else { "false" });
        set_class(&self.split_button, "is-on", split);
        if let Ok(Some(label)) = self.split_button.query_selector(".action__label") {
            label.set_text_content(Some(if split { "одна" } else { "две" }));
        }
        let split_title = if split {
            "Закрыть вторую заметку (Ctrl+Alt+2)"
        } else {
            "Разделить экран (Ctrl+Alt+2)"
        };
        let _ = self.split_button.set_attribute("title", split_title);
        let _ = self.split_button.set_attribute(
            "aria-label",
            if split {
                "Закрыть вторую заметку"
            } else {
                "Разделить экран"
            },
        );

        self.update_theme_button();
        self.render_panes();
        self.render_list();
        self.update_document_title();
    }

    fn render_panes(&self) {
        let state = self.state.borrow();
        let split = state.session.split;
        let active_pane = state.session.active_pane.min(1);
        let preview_on = state.session.preview;

        for pane in 0..2 {
            let note_id = state.session.pane_note(pane).map(str::to_string);
            if let Some(id) = note_id.as_deref() {
                let _ = self.panes[pane].set_attribute("data-note-id", id);
            } else {
                let _ = self.panes[pane].remove_attribute("data-note-id");
            }
            let note = note_id
                .as_deref()
                .and_then(|id| state.notes.iter().find(|note| note.id == id));
            if let Some(note) = note {
                if let Some(node) = self.pane_counts.get(pane) {
                    node.set_text_content(Some(&note.counts_label()));
                }
                if let Some(editor) = self.editors.get(pane) {
                    if editor.value() != note.body {
                        editor.set_value(&note.body);
                    }
                }
            } else {
                if let Some(node) = self.pane_counts.get(pane) {
                    node.set_text_content(Some(""));
                }
                if let Some(editor) = self.editors.get(pane) {
                    editor.set_value("");
                }
            }

            if let Some(preview) = self.previews.get(pane) {
                if preview_on {
                    let html = note
                        .map(|note| markdown::render_with_images(&note.body, &self.images.borrow()))
                        .unwrap_or_default();
                    preview.set_inner_html(&html);
                } else {
                    preview.set_inner_html("");
                }
                let _ = preview.set_attribute(
                    "aria-hidden",
                    if preview_on { "false" } else { "true" },
                );
            }

            let active = if split {
                pane == active_pane
            } else {
                pane == 0
            };
            self.extra_cursors.borrow_mut()[pane].clear();
            if let Some(slot) = self.prev_values.borrow_mut().get_mut(pane) {
                *slot = self.editors[pane].value();
            }
            self.update_cursors(pane);
            set_class(&self.panes[pane], "is-active", active);
            let _ = self.panes[pane].set_attribute(
                "aria-hidden",
                if split || pane == 0 { "false" } else { "true" },
            );
        }
    }

    fn render_list(&self) {
        let state = self.state.borrow();
        let scroll = self.list.scroll_top();
        self.list.set_inner_html("");

        if state.notes.is_empty() {
            let empty = self.el("div");
            empty.set_class_name("note-list__empty");
            empty.set_text_content(Some("Пока нет заметок"));
            let _ = self.list.append_child(&empty);
        } else {
            for note in &state.notes {
                let item = self.build_note_item(note, &state.session);
                let _ = self.list.append_child(&item);
            }
        }
        let cache = self.build_cache_item();
        let _ = self.list.append_child(&cache);

        let count = state.notes.len();
        self.note_count.set_text_content(Some(&count.to_string()));
        let label = format!(
            "{} {}",
            count,
            plural(count, "заметка", "заметки", "заметок")
        );
        self.sidebar_meta.set_text_content(Some(&label));
        let _ = self.list.set_scroll_top(scroll);
    }

    /// Pinned row at the bottom of the list: the picture cache.
    fn build_cache_item(&self) -> Element {
        let (count, chars) = {
            let images = self.images.borrow();
            (
                images.len(),
                images.values().map(String::len).sum::<usize>(),
            )
        };
        let kb = (chars + 1023) / 1024;

        let item = self.el("div");
        item.set_class_name("cache-item");
        let _ = item.set_attribute("role", "listitem");
        let _ = item.set_attribute(
            "title",
            "Картинки из заметок хранятся здесь. Очистка удалит их, ссылки в тексте останутся.",
        );

        let badge = self.el("span");
        badge.set_class_name("cache-item__icon");
        badge.set_inner_html(&icon("image", ""));

        let text = self.el("span");
        text.set_class_name("cache-item__text");
        let title = self.el("span");
        title.set_class_name("cache-item__title");
        title.set_text_content(Some("кеш картинок"));
        let meta = self.el("span");
        meta.set_class_name("cache-item__meta");
        meta.set_text_content(Some(&format!(
            "{} {} · {} КБ",
            count,
            plural(count, "картинка", "картинки", "картинок"),
            kb
        )));
        let _ = text.append_child(&title);
        let _ = text.append_child(&meta);

        let clear = self.el("button");
        clear.set_class_name("cache-item__clear");
        let _ = clear.set_attribute("type", "button");
        let _ = clear.set_attribute("data-act", "cache-clear");
        let _ = clear.set_attribute("title", "Очистить кеш картинок");
        let _ = clear.set_attribute("aria-label", "Очистить кеш картинок");
        clear.set_inner_html(&icon("trash", ""));

        let _ = item.append_child(&badge);
        let _ = item.append_child(&text);
        let _ = item.append_child(&clear);
        item
    }

    fn build_note_item(&self, note: &Note, session: &Session) -> Element {
        let active_id = session.pane_note(session.active_pane.min(1));
        let is_active = active_id == Some(note.id.as_str());
        let is_open = session.is_open(&note.id);

        let item = self.el("div");
        let mut classes = String::from("note-item");
        if is_active {
            classes.push_str(" is-active");
        }
        if is_open {
            classes.push_str(" is-open");
        }
        item.set_class_name(&classes);
        let _ = item.set_attribute("data-id", &note.id);
        let _ = item.set_attribute("role", "listitem");
        let _ = item.set_attribute("draggable", "true");
        let _ = item.set_attribute(
            "title",
            "Перетащите, чтобы изменить порядок (Alt+↑/↓ с клавиатуры)",
        );

        let grip = self.el("span");
        grip.set_class_name("note-item__grip");
        let _ = grip.set_attribute("aria-hidden", "true");
        grip.set_text_content(Some("⠿"));
        let _ = item.append_child(&grip);

        let open = self.el("button");
        open.set_class_name("note-item__open");
        let _ = open.set_attribute("type", "button");
        let _ = open.set_attribute("data-act", "note-open");
        let _ = open.set_attribute("aria-label", &format!("Открыть «{}»", note.title()));

        let top = self.el("span");
        top.set_class_name("note-item__top");
        let title = self.el("span");
        title.set_class_name("note-item__title");
        title.set_text_content(Some(&note.title()));
        let _ = title.set_attribute("title", &note.title());
        let _ = top.append_child(&title);

        let mut chips_populated = false;
        let chips = self.el("span");
        chips.set_class_name("note-item__chips");
        for pane in 0..2 {
            if session.split && session.pane_note(pane) == Some(note.id.as_str()) {
                let chip = self.el("span");
                let mut chip_class = String::from("chip");
                if session.split && session.active_pane == pane {
                    chip_class.push_str(" is-active");
                }
                chip.set_class_name(&chip_class);
                chip.set_text_content(Some(if pane == 0 { "1" } else { "2" }));
                let _ = chip.set_attribute(
                    "title",
                    if pane == 0 {
                        "Открыта в первой половине"
                    } else {
                        "Открыта во второй половине"
                    },
                );
                let _ = chips.append_child(&chip);
                chips_populated = true;
            }
        }
        if chips_populated {
            let _ = top.append_child(&chips);
        }

        let meta = self.el("span");
        meta.set_class_name("note-item__meta");
        meta.set_text_content(Some(&note.list_meta()));
        let _ = open.append_child(&top);
        let _ = open.append_child(&meta);
        let _ = item.append_child(&open);

        let acts = self.el("div");
        acts.set_class_name("note-item__acts");
        let rename_button = self.icon_button("note-rename", "rename", "Переименовать заметку");
        let split_button = self.icon_button(
            "note-split",
            "split",
            "Открыть во второй половине (разделить экран)",
        );
        let delete_button = self.icon_button("note-delete", "trash", "Удалить заметку");
        let _ = acts.append_child(&rename_button);
        let _ = acts.append_child(&split_button);
        let _ = acts.append_child(&delete_button);
        let _ = item.append_child(&acts);

        item
    }

    fn focus_note_item(&self, id: &str) {
        let selector = format!(".note-item[data-id=\"{id}\"] .note-item__open");
        if let Ok(Some(node)) = self.list.query_selector(&selector) {
            if let Ok(button) = node.dyn_into::<HtmlElement>() {
                let _ = button.focus();
            }
        }
    }

    fn icon_button(&self, action: &str, icon_name: &str, label: &str) -> Element {
        let button = self.el("button");
        button.set_class_name("note-item__act");
        let _ = button.set_attribute("type", "button");
        let _ = button.set_attribute("data-act", action);
        let _ = button.set_attribute("title", label);
        let _ = button.set_attribute("aria-label", label);
        button.set_inner_html(&icon(icon_name, ""));
        button
    }

    fn update_list_item(&self, id: &str, title: &str, meta: &str) {
        let selector = format!(".note-item[data-id=\"{id}\"]");
        let Ok(Some(item)) = self.list.query_selector(&selector) else {
            return;
        };
        if let Ok(Some(node)) = item.query_selector(".note-item__title") {
            node.set_text_content(Some(title));
            let _ = node.set_attribute("title", title);
        }
        if let Ok(Some(node)) = item.query_selector(".note-item__meta") {
            node.set_text_content(Some(meta));
        }
        if let Ok(Some(node)) = item.query_selector(".note-item__open") {
            let _ = node.set_attribute("aria-label", &format!("Открыть «{title}»"));
        }
    }

    fn update_document_title(&self) {
        let title = {
            let state = self.state.borrow();
            let pane = state.session.active_pane.min(1);
            state
                .session
                .pane_note(pane)
                .and_then(|id| state.notes.iter().find(|note| note.id == id))
                .map(|note| note.title())
                .unwrap_or_else(|| "заметки".into())
        };
        let full = if title == "Без названия" {
            "plain — заметки".to_string()
        } else {
            format!("{title} — plain")
        };
        self.document.set_title(&full);
    }

    fn update_theme_button(&self) {
        let theme = self.theme.get();
        let (icon_name, label) = match theme {
            Theme::Light => ("moon", "Тёмная тема"),
            Theme::Dark => ("sun", "Светлая тема"),
        };
        self.theme_button.set_inner_html(&icon(icon_name, ""));
        let _ = self.theme_button.set_attribute("title", label);
        let _ = self.theme_button.set_attribute("aria-label", label);
    }

    fn is_narrow(&self) -> bool {
        self.window
            .inner_width()
            .ok()
            .and_then(|value| value.as_f64())
            .unwrap_or(1024.0)
            <= MOBILE_BREAKPOINT
    }

    fn focus_pane_current(&self) {
        let pane = {
            let state = self.state.borrow();
            if state.session.split {
                state.session.active_pane.min(1)
            } else {
                0
            }
        };
        if let Some(editor) = self.editors.get(pane) {
            let _ = editor.focus();
        }
    }

    fn focus_if_wide(&self) {
        if !self.is_narrow() {
            self.focus_pane_current();
        }
    }

    fn el(&self, tag: &str) -> Element {
        self.document
            .create_element(tag)
            .expect("create_element should not fail")
    }
}

fn task_marker(line: &str) -> Option<usize> {
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() && (bytes[i] == b' ' || bytes[i] == b'\t') {
        i += 1;
    }
    let mut digits = false;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        digits = true;
        i += 1;
    }
    if digits {
        if i >= bytes.len() || (bytes[i] != b'.' && bytes[i] != b')') {
            return None;
        }
        i += 1;
    } else if i < bytes.len() && matches!(bytes[i], b'-' | b'*' | b'+') {
        i += 1;
    } else {
        return None;
    }
    if i >= bytes.len() || bytes[i] != b' ' {
        return None;
    }
    i += 1;
    if i + 2 >= bytes.len() || bytes[i] != b'[' || bytes[i + 2] != b']' {
        return None;
    }
    if !matches!(bytes[i + 1], b' ' | b'x' | b'X') {
        return None;
    }
    Some(i)
}

fn line_bounds(value: &str, byte: usize) -> (usize, usize) {
    let start = value[..byte]
        .rfind('\n')
        .map(|index| index + 1)
        .unwrap_or(0);
    let end = value[byte..]
        .find('\n')
        .map(|index| byte + index)
        .unwrap_or(value.len());
    (start, end)
}

fn set_class(element: &Element, class: &str, enabled: bool) {
    let list = element.class_list();
    if list.contains(class) == enabled {
        return;
    }
    let tokens = js_sys::Array::new();
    tokens.push(&JsValue::from_str(class));
    if enabled {
        let _ = list.add(&tokens);
    } else {
        let _ = list.remove(&tokens);
    }
}

fn query_el(root: &Element, selector: &str) -> Element {
    root.query_selector(selector)
        .ok()
        .flatten()
        .unwrap_or_else(|| panic!("не найден элемент {selector}"))
}

fn query_typed<T: JsCast>(root: &Element, selector: &str) -> T {
    query_el(root, selector)
        .dyn_into::<T>()
        .map_err(|_| ())
        .unwrap_or_else(|_| panic!("неверный тип элемента {selector}"))
}

fn export_filename(title: &str) -> String {
    let slug = util::slugify(title);
    let date = util::date_stamp();
    if slug.is_empty() {
        format!("plain-{date}.md")
    } else {
        format!("plain-{date}-{slug}.md")
    }
}

fn short_filename(filename: &str) -> String {
    let name = filename.trim();
    if name.is_empty() {
        return "заметка".into();
    }
    let mut short: String = name.chars().take(32).collect();
    if name.chars().count() > 32 {
        short.push('…');
    }
    short
}

fn is_image_file(file: &File) -> bool {
    if file.type_().starts_with("image/") {
        return true;
    }
    let name = file.name().to_lowercase();
    [".png", ".jpg", ".jpeg", ".gif", ".webp", ".avif", ".bmp", ".svg"]
        .iter()
        .any(|ext| name.ends_with(ext))
}

fn first_image_file(data: &DataTransfer) -> Option<File> {
    if let Some(files) = data.files() {
        for index in 0..files.length() {
            if let Some(file) = files.get(index) {
                if is_image_file(&file) {
                    return Some(file);
                }
            }
        }
    }
    let items = data.items();
    for index in 0..items.length() {
        let Some(item) = items.get(index) else {
            continue;
        };
        if item.kind() != "file" || !item.type_().starts_with("image/") {
            continue;
        }
        if let Some(file) = item.get_as_file().ok().flatten() {
            return Some(file);
        }
    }
    None
}

/// `![alt](data:image/…)` -> `![alt](img-…)`, collecting the data separately.
fn rewrite_data_urls(body: &str, images: &mut HashMap<String, String>) -> String {
    rewrite_data_urls_with(body, images, util::image_id)
}

fn rewrite_data_urls_with<F: FnMut() -> String>(
    body: &str,
    images: &mut HashMap<String, String>,
    mut next_id: F,
) -> String {
    const MARK: &str = "](data:image/";
    if !body.contains(MARK) {
        return body.to_string();
    }
    let mut out = String::with_capacity(body.len());
    let mut rest = body;
    while let Some(pos) = rest.find(MARK) {
        let after = &rest[pos + 1..];
        let Some(end) = after.find(')') else {
            break;
        };
        let data = &after[1..end];
        let token = match images.iter().find(|(_, value)| value.as_str() == data) {
            Some((id, _)) => id.clone(),
            None => {
                let id = next_id();
                images.insert(id.clone(), data.to_string());
                id
            }
        };
        out.push_str(&rest[..pos + 1]);
        out.push('(');
        out.push_str(&token);
        out.push(')');
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

/// `![alt](img-…)` -> `![alt](data:image/…)` for a self-contained export.
fn expand_image_tokens(body: &str, images: &HashMap<String, String>) -> String {
    const MARK: &str = "](img-";
    if !body.contains(MARK) {
        return body.to_string();
    }
    let mut out = String::with_capacity(body.len());
    let mut rest = body;
    while let Some(pos) = rest.find(MARK) {
        let after = &rest[pos + 1..];
        let Some(end) = after.find(')') else {
            break;
        };
        let id = &after[1..end];
        out.push_str(&rest[..pos + 1]);
        out.push('(');
        match images.get(id) {
            Some(data) => out.push_str(data),
            None => out.push_str(id),
        }
        out.push(')');
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

fn collect_image_ids(body: &str, out: &mut std::collections::HashSet<String>) {
    const MARK: &str = "](img-";
    let mut rest = body;
    while let Some(pos) = rest.find(MARK) {
        let after = &rest[pos + 1..];
        let Some(end) = after.find(')') else {
            break;
        };
        out.insert(after[1..end].to_string());
        rest = &after[end + 1..];
    }
}

#[cfg(test)]
mod image_tests {
    use super::{collect_image_ids, expand_image_tokens, rewrite_data_urls_with};
    use std::collections::{HashMap, HashSet};

    fn tokenize(body: &str, images: &mut HashMap<String, String>) -> String {
        let mut counter = 0usize;
        rewrite_data_urls_with(body, images, || {
            counter += 1;
            format!("img-test-{counter}")
        })
    }

    #[test]
    fn data_urls_become_short_ids_and_come_back() {
        let mut images = HashMap::new();
        let body = "до\n\n![схема](data:image/png;base64,AAAA)\n\nпосле";
        let tokenized = tokenize(body, &mut images);
        assert!(!tokenized.contains("data:image"), "{tokenized}");
        assert!(tokenized.contains("![схема](img-test-1)"), "{tokenized}");
        assert_eq!(images.len(), 1);
        assert_eq!(expand_image_tokens(&tokenized, &images), body);

        let mut ids = HashSet::new();
        collect_image_ids(&tokenized, &mut ids);
        assert_eq!(ids.len(), 1);
    }

    #[test]
    fn the_same_image_reuses_its_id() {
        let mut images = HashMap::new();
        let url = "data:image/png;base64,BBBB";
        let first = tokenize(&format!("![a]({url})"), &mut images);
        let second = tokenize(&format!("![b]({url})"), &mut images);
        assert_eq!(images.len(), 1);
        assert!(first.ends_with("(img-test-1)"), "{first}");
        assert!(second.ends_with("(img-test-1)"), "{second}");
    }

    #[test]
    fn text_without_images_is_untouched() {
        let mut images = HashMap::new();
        let body = "![alt](https://example.com/a.png)\n\n![x](img-unknown)";
        assert_eq!(tokenize(body, &mut images), body);
        assert!(images.is_empty());
        assert_eq!(expand_image_tokens(body, &images), body);
    }
}

/// One edit produced at the primary caret and replayed at an extra caret.
enum TextEdit {
    Insert { pos: usize, len: usize },
    Delete { start: usize, end: usize },
}

impl TextEdit {
    fn start(&self) -> usize {
        match self {
            TextEdit::Insert { pos, .. } => *pos,
            TextEdit::Delete { start, .. } => *start,
        }
    }
}

fn advance_chars(text: &str, mut pos: usize, count: usize) -> usize {
    for _ in 0..count {
        if pos >= text.len() {
            break;
        }
        match text[pos..].chars().next() {
            Some(ch) => pos += ch.len_utf8(),
            None => break,
        }
    }
    pos
}

fn retreat_chars(text: &str, mut pos: usize, count: usize) -> usize {
    for _ in 0..count {
        if pos == 0 {
            break;
        }
        match text[..pos].chars().next_back() {
            Some(ch) => pos -= ch.len_utf8(),
            None => break,
        }
    }
    pos
}

fn image_alt(filename: &str) -> String {
    let name = filename.rsplit_once('.').map(|(stem, _)| stem).unwrap_or(filename);
    let mut alt: String = name
        .chars()
        .map(|ch| match ch {
            '[' | ']' | '\n' | '\r' | '\t' => ' ',
            other => other,
        })
        .collect();
    alt = alt.split_whitespace().collect::<Vec<_>>().join(" ");
    if alt.is_empty() {
        return "изображение".into();
    }
    let mut short: String = alt.chars().take(60).collect();
    if alt.chars().count() > 60 {
        short.push('…');
    }
    short
}
