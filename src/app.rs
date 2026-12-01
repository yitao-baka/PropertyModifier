use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

use crate::metadata::{
    self, CustomProperty, CustomValueKind, FieldSet, FieldSlot, FileAttributes, FormatKind,
    LoadedDocument,
};
use crate::{AppWindow, CustomPropertyRow};

struct AppState {
    document: Option<LoadedDocument>,
    metadata_dirty: bool,
    attributes_dirty: bool,
}

impl AppState {
    fn new() -> Self {
        Self {
            document: None,
            metadata_dirty: false,
            attributes_dirty: false,
        }
    }

    fn dirty(&self) -> bool {
        self.metadata_dirty || self.attributes_dirty
    }
}

pub struct AppController {
    ui: slint::Weak<AppWindow>,
    state: Rc<RefCell<AppState>>,
    custom_model: Rc<VecModel<CustomPropertyRow>>,
}

impl AppController {
    pub fn new(ui: &AppWindow) -> Self {
        ui.set_dark_mode(system_uses_dark_theme());
        let custom_model = Rc::new(VecModel::default());
        ui.set_custom_properties(custom_model.clone().into());

        let controller = Self {
            ui: ui.as_weak(),
            state: Rc::new(RefCell::new(AppState::new())),
            custom_model,
        };
        controller.attach_callbacks(ui);
        controller
    }

    pub fn open_initial(&self, path: impl AsRef<Path>) {
        let path = path.as_ref().to_path_buf();
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        if let Err(error) = load_and_display(&ui, &self.state, &self.custom_model, &path, None) {
            show_toast(&ui, format!("无法打开文件：{error:#}"), true);
        }
    }
}

impl AppController {
    fn attach_callbacks(&self, ui: &AppWindow) {
        {
            let weak = ui.as_weak();
            let state = self.state.clone();
            let model = self.custom_model.clone();
            ui.on_open_requested(move || {
                let Some(ui) = weak.upgrade() else { return };
                if let Some(path) = choose_open_file() {
                    if let Err(error) = load_and_display(&ui, &state, &model, &path, None) {
                        show_toast(&ui, format!("无法打开文件：{error:#}"), true);
                    }
                }
            });
        }
        {
            let weak = ui.as_weak();
            let state = self.state.clone();
            let model = self.custom_model.clone();
            ui.on_native_drop_init_requested(move || {
                let Some(ui) = weak.upgrade() else { return };
                let event_weak = weak.clone();
                let event_state = state.clone();
                let event_model = model.clone();
                #[cfg(windows)]
                if let Err(error) = crate::drop_target::install(
                    &ui.window(),
                    Box::new(move |event| {
                        use crate::drop_target::DropEvent;
                        let Some(ui) = event_weak.upgrade() else {
                            return;
                        };
                        match event {
                            DropEvent::Hover => ui.set_native_drop_active(true),
                            DropEvent::Leave => ui.set_native_drop_active(false),
                            DropEvent::Drop(path) => {
                                ui.set_native_drop_active(false);
                                if !path.is_file() {
                                    show_toast(&ui, "请拖入一个文件，而不是文件夹。", true);
                                    return;
                                }
                                if let Err(error) =
                                    load_and_display(&ui, &event_state, &event_model, &path, None)
                                {
                                    show_toast(&ui, format!("无法打开文件：{error:#}"), true);
                                }
                            }
                        }
                    }),
                ) {
                    show_toast(&ui, format!("无法启用文件拖放：{error}"), true);
                }
                #[cfg(not(windows))]
                {
                    let _ = (&event_weak, &event_state, &event_model);
                }
            });
        }
        {
            let weak = ui.as_weak();
            let state = self.state.clone();
            let model = self.custom_model.clone();
            ui.on_save_requested(move || {
                let Some(ui) = weak.upgrade() else { return };
                if let Err(error) = save_current(&ui, &state, &model, false) {
                    show_toast(&ui, format!("保存失败：{error:#}"), true);
                }
            });
        }
        {
            let weak = ui.as_weak();
            let state = self.state.clone();
            let model = self.custom_model.clone();
            ui.on_save_as_requested(move || {
                let Some(ui) = weak.upgrade() else { return };
                if let Err(error) = save_current(&ui, &state, &model, true) {
                    show_toast(&ui, format!("另存为失败：{error:#}"), true);
                }
            });
        }
        {
            let weak = ui.as_weak();
            let state = self.state.clone();
            let model = self.custom_model.clone();
            ui.on_reset_requested(move || {
                let Some(ui) = weak.upgrade() else { return };
                let path = state
                    .borrow()
                    .document
                    .as_ref()
                    .map(|document| document.file.path.clone());
                if let Some(path) = path {
                    if let Err(error) = load_and_display(
                        &ui,
                        &state,
                        &model,
                        &path,
                        Some("已放弃未保存的修改。".into()),
                    ) {
                        show_toast(&ui, format!("重新读取失败：{error:#}"), true);
                    }
                }
            });
        }
        {
            let weak = ui.as_weak();
            let state = self.state.clone();
            ui.on_close_requested(move || {
                if let Some(ui) = weak.upgrade() {
                    if confirm_close(&state) {
                        let _ = ui.hide();
                    }
                }
            });
        }
        {
            let weak = ui.as_weak();
            let state = self.state.clone();
            ui.on_field_changed(move || {
                let Some(ui) = weak.upgrade() else { return };
                let mut state = state.borrow_mut();
                if state
                    .document
                    .as_ref()
                    .is_some_and(|doc| doc.metadata_editable)
                {
                    state.metadata_dirty = true;
                    mark_dirty_ui(&ui);
                }
            });
        }
        {
            let weak = ui.as_weak();
            let state = self.state.clone();
            ui.on_attribute_changed(move || {
                let Some(ui) = weak.upgrade() else { return };
                let mut state = state.borrow_mut();
                if state.document.is_some() {
                    state.attributes_dirty = true;
                    mark_dirty_ui(&ui);
                }
            });
        }
        {
            let weak = ui.as_weak();
            let state = self.state.clone();
            let model = self.custom_model.clone();
            ui.on_custom_add_requested(move || {
                let Some(ui) = weak.upgrade() else { return };
                let can_add = state
                    .borrow()
                    .document
                    .as_ref()
                    .is_some_and(|doc| doc.metadata_editable && doc.custom_enabled);
                if !can_add {
                    return;
                }
                model.push(CustomPropertyRow {
                    name: "新属性".into(),
                    value: "".into(),
                    kind: 0,
                    kind_label: "文本".into(),
                });
                state.borrow_mut().metadata_dirty = true;
                mark_dirty_ui(&ui);
            });
        }
        {
            let weak = ui.as_weak();
            let state = self.state.clone();
            let model = self.custom_model.clone();
            ui.on_custom_delete_requested(move |index| {
                let Some(ui) = weak.upgrade() else { return };
                let index = index as usize;
                if index < model.row_count() {
                    model.remove(index);
                    state.borrow_mut().metadata_dirty = true;
                    mark_dirty_ui(&ui);
                }
            });
        }
        {
            let weak = ui.as_weak();
            let state = self.state.clone();
            let model = self.custom_model.clone();
            ui.on_custom_changed(move |index, field, value| {
                let Some(ui) = weak.upgrade() else { return };
                let index = index as usize;
                let Some(mut row) = model.row_data(index) else {
                    return;
                };
                if field == 0 {
                    row.name = value;
                } else {
                    row.value = value;
                }
                model.set_row_data(index, row);
                state.borrow_mut().metadata_dirty = true;
                mark_dirty_ui(&ui);
            });
        }
        {
            let weak = ui.as_weak();
            let state = self.state.clone();
            let model = self.custom_model.clone();
            ui.on_custom_kind_changed(move |index, kind| {
                let Some(ui) = weak.upgrade() else { return };
                let index = index as usize;
                let Some(mut row) = model.row_data(index) else {
                    return;
                };
                row.kind = kind;
                row.kind_label = CustomValueKind::from_index(kind).label().into();
                model.set_row_data(index, row);
                state.borrow_mut().metadata_dirty = true;
                mark_dirty_ui(&ui);
            });
        }

        let weak = ui.as_weak();
        let state = self.state.clone();
        ui.window().on_close_requested(move || {
            let _ = weak.upgrade();
            if confirm_close(&state) {
                slint::CloseRequestResponse::HideWindow
            } else {
                slint::CloseRequestResponse::KeepWindowShown
            }
        });
    }
}

const SUPPORTED_EXTENSIONS: &[&str] = &[
    "docx", "docm", "dotx", "dotm", "doc", "xlsx", "xlsm", "xltx", "xltm", "xls", "pptx", "pptm",
    "potx", "potm", "ppsx", "ppsm", "ppt", "pdf", "odt", "ods", "odp", "jpg", "jpeg", "png", "tif",
    "tiff", "webp", "mkv", "mka", "webm", "mp3", "flac", "m4a", "mp4", "m4v", "ogg", "opus", "wav",
    "aiff", "aac", "ape", "wv", "mpc",
];

fn choose_open_file() -> Option<PathBuf> {
    rfd::FileDialog::new()
        .set_title("打开文件")
        .add_filter("支持的文件", SUPPORTED_EXTENSIONS)
        .add_filter("所有文件", &["*"])
        .pick_file()
}

fn normalized_save_path(source: &Path, selected: PathBuf) -> Result<PathBuf, String> {
    let source_extension = source
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let selected_extension = selected
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();

    if selected_extension.is_empty() && !source_extension.is_empty() {
        let mut selected = selected;
        selected.set_extension(&source_extension);
        return Ok(selected);
    }
    if !source_extension.is_empty()
        && !selected_extension.is_empty()
        && source_extension != selected_extension
    {
        return Err(format!(
            "另存为需要保持原扩展名 .{source_extension}，不能改为 .{selected_extension}"
        ));
    }
    Ok(selected)
}

fn choose_save_file(source: &Path) -> Result<Option<PathBuf>, String> {
    let file_name = source
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("metadata")
        .to_string();
    let extension = source
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let mut dialog = rfd::FileDialog::new()
        .set_title("另存为")
        .set_file_name(&file_name);
    if let Some(parent) = source.parent() {
        dialog = dialog.set_directory(parent);
    }
    if !extension.is_empty() {
        dialog = dialog.add_filter(
            format!("{} 文件", extension.to_ascii_uppercase()),
            &[extension.as_str()],
        );
    }
    let Some(path) = dialog.save_file() else {
        return Ok(None);
    };
    normalized_save_path(source, path).map(Some)
}

fn show_toast(ui: &AppWindow, text: impl Into<SharedString>, error: bool) {
    ui.set_toast_visible(false);
    ui.set_toast_text(text.into());
    ui.set_toast_error(error);
    ui.set_toast_visible(true);
}

fn confirm_metadata_structure_change(document: &LoadedDocument) -> bool {
    if !document.requires_write_confirmation() {
        return true;
    }
    let Some(notice) = &document.write_notice else {
        return true;
    };
    rfd::MessageDialog::new()
        .set_title("确认更改文件结构")
        .set_description(format!(
            "{}

程序会先创建 .bak 备份，再通过临时文件和原子替换保存。是否继续？",
            notice.message
        ))
        .set_level(rfd::MessageLevel::Warning)
        .set_buttons(rfd::MessageButtons::OkCancel)
        .show()
        == rfd::MessageDialogResult::Ok
}

fn confirm_close(state: &Rc<RefCell<AppState>>) -> bool {
    if !state.borrow().dirty() {
        return true;
    }
    rfd::MessageDialog::new()
        .set_title("未保存的修改")
        .set_description("当前文件还有未保存的修改，确定放弃并退出吗？")
        .set_level(rfd::MessageLevel::Warning)
        .set_buttons(rfd::MessageButtons::OkCancel)
        .show()
        == rfd::MessageDialogResult::Ok
}

fn mark_dirty_ui(ui: &AppWindow) {
    ui.set_dirty(true);
    ui.set_read_state_kind(1);
    ui.set_read_state_text("有未保存修改".into());
    ui.set_save_state_kind(2);
    ui.set_save_state_text("未保存".into());
}

fn mark_clean_ui(ui: &AppWindow) {
    ui.set_dirty(false);
    ui.set_read_state_kind(0);
    ui.set_read_state_text("已读取".into());
    ui.set_save_state_kind(1);
    ui.set_save_state_text("已保存".into());
}

fn load_and_display(
    ui: &AppWindow,
    state: &Rc<RefCell<AppState>>,
    custom_model: &Rc<VecModel<CustomPropertyRow>>,
    path: &Path,
    feedback: Option<String>,
) -> Result<(), String> {
    let absolute =
        std::path::absolute(path).map_err(|error| format!("无法解析文件路径：{error}"))?;
    let document = metadata::load_document(&absolute).map_err(|error| format!("{error:#}"))?;
    let file_name = document.file.name.clone();
    let message = feedback.unwrap_or_else(|| format!("已打开 {file_name}"));
    ui.set_active_group(
        if document.fields.enabled_count(0..metadata::FIELD_COUNT) > 0 {
            0
        } else {
            3
        },
    );
    install_document(
        ui,
        state,
        custom_model,
        document,
        "已从磁盘读取".to_string(),
        message,
    );
    Ok(())
}

fn collect_fields(ui: &AppWindow, document: &LoadedDocument) -> FieldSet {
    let mut fields = document.fields.clone();
    let values: [String; metadata::FIELD_COUNT] = [
        ui.get_value0().to_string(),
        ui.get_value1().to_string(),
        ui.get_value2().to_string(),
        ui.get_value3().to_string(),
        ui.get_value4().to_string(),
        ui.get_value5().to_string(),
        ui.get_value6().to_string(),
        ui.get_value7().to_string(),
        ui.get_value8().to_string(),
        ui.get_value9().to_string(),
        ui.get_value10().to_string(),
        ui.get_value11().to_string(),
        ui.get_value12().to_string(),
        ui.get_value13().to_string(),
        ui.get_value14().to_string(),
        ui.get_value15().to_string(),
    ];
    fields.assign_ui_values(&values);
    fields
}

fn collect_custom(model: &Rc<VecModel<CustomPropertyRow>>) -> Vec<CustomProperty> {
    (0..model.row_count())
        .filter_map(|index| model.row_data(index))
        .map(|row| {
            CustomProperty::new(
                row.name.to_string(),
                row.value.to_string(),
                CustomValueKind::from_index(row.kind),
            )
        })
        .collect()
}

fn collect_attributes(ui: &AppWindow) -> FileAttributes {
    FileAttributes {
        readonly: ui.get_attr_readonly(),
        hidden: ui.get_attr_hidden(),
        archive: ui.get_attr_archive(),
    }
}

fn save_current(
    ui: &AppWindow,
    state: &Rc<RefCell<AppState>>,
    custom_model: &Rc<VecModel<CustomPropertyRow>>,
    save_as: bool,
) -> Result<(), String> {
    let (document, fields, custom, attributes, write_metadata, target) = {
        let state = state.borrow();
        let document = state
            .document
            .as_ref()
            .ok_or_else(|| "尚未打开文件".to_string())?
            .clone();
        let fields = collect_fields(ui, &document);
        let custom = if document.custom_enabled {
            collect_custom(custom_model)
        } else {
            Vec::new()
        };
        let attributes = collect_attributes(ui);
        let write_metadata = if save_as {
            document.metadata_editable
        } else {
            state.metadata_dirty && document.metadata_editable
        };
        let target = if save_as {
            let Some(path) = choose_save_file(&document.file.path)? else {
                return Ok(());
            };
            path
        } else {
            document.file.path.clone()
        };
        (document, fields, custom, attributes, write_metadata, target)
    };

    if write_metadata && !confirm_metadata_structure_change(&document) {
        show_toast(ui, "已取消保存，原文件未更改。", false);
        return Ok(());
    }

    ui.set_busy(true);
    ui.set_read_state_kind(2);
    ui.set_read_state_text(
        if write_metadata {
            "正在写入文件"
        } else {
            "正在更新属性"
        }
        .into(),
    );
    let result = metadata::save_document(
        &document,
        &fields,
        &custom,
        attributes,
        &target,
        write_metadata,
    );
    ui.set_busy(false);

    match result {
        Ok(saved) => {
            let loaded = match metadata::load_document(&target) {
                Ok(loaded) => loaded,
                Err(error) => {
                    mark_dirty_ui(ui);
                    return Err(format!("文件已写入，但重新读取失败：{error:#}"));
                }
            };
            let message = if let Some(backup) = saved.backup_path {
                let backup_name = backup
                    .file_name()
                    .and_then(|value| value.to_str())
                    .unwrap_or("备份文件");
                format!("已保存修改，备份：{backup_name}")
            } else if write_metadata {
                "元数据已保存。".to_string()
            } else {
                "文件属性已更新。".to_string()
            };
            let last_saved = format!("上次保存 {}", chrono::Local::now().format("%H:%M"));
            install_document(ui, state, custom_model, loaded, last_saved, message);
            Ok(())
        }
        Err(error) => {
            mark_dirty_ui(ui);
            Err(format!("{error:#}"))
        }
    }
}

fn options_with_current(defaults: &[&str], current: &str) -> Vec<SharedString> {
    let mut options: Vec<SharedString> = vec![SharedString::default()];
    options.extend(defaults.iter().map(|value| (*value).into()));
    let current = current.trim();
    if !current.is_empty() && !options.iter().any(|value| value.as_str() == current) {
        options.push(current.into());
    }
    options
}

fn color_from_rgb(rgb: (u8, u8, u8)) -> slint::Color {
    slint::Color::from_rgb_u8(rgb.0, rgb.1, rgb.2)
}

fn file_type_label(document: &LoadedDocument) -> String {
    document.file.format.type_label().to_string()
}

fn install_document(
    ui: &AppWindow,
    state: &Rc<RefCell<AppState>>,
    custom_model: &Rc<VecModel<CustomPropertyRow>>,
    document: LoadedDocument,
    last_saved: String,
    toast_message: String,
) {
    let metadata_editable = document.metadata_editable;
    let read_only = document.read_only_reason.is_some();
    update_document_ui(ui, custom_model, &document, &last_saved);
    {
        let mut state = state.borrow_mut();
        state.document = Some(document);
        state.metadata_dirty = false;
        state.attributes_dirty = false;
    }
    mark_clean_ui(ui);
    if !metadata_editable {
        ui.set_save_state_kind(0);
        ui.set_save_state_text(
            if read_only {
                "只读"
            } else {
                "仅文件属性"
            }
            .into(),
        );
    }
    show_toast(ui, toast_message, false);
}

fn update_document_ui(
    ui: &AppWindow,
    custom_model: &Rc<VecModel<CustomPropertyRow>>,
    document: &LoadedDocument,
    last_saved: &str,
) {
    ui.set_has_file(true);
    ui.set_file_name(document.file.name.clone().into());
    ui.set_file_type(file_type_label(document).into());
    ui.set_file_size(document.file.size_display.clone().into());
    ui.set_file_path(document.file.path_display().into());
    ui.set_file_dir(
        document
            .file
            .path
            .parent()
            .map(|path| path.display().to_string())
            .unwrap_or_default()
            .into(),
    );
    ui.set_format_code(
        if document.file.extension.is_empty() {
            document.format.extension_code().to_string()
        } else {
            document.file.extension.to_ascii_uppercase()
        }
        .into(),
    );
    ui.set_format_label(document.format.format_label().into());
    ui.set_modified_short(document.modified_compact().into());
    ui.set_badge_text(document.format.badge_text().into());
    ui.set_file_icon(file_icon_for_path(&document.file.path).unwrap_or_default());
    let (foreground, fill, stroke) = document.format.badge_colors();
    ui.set_badge_foreground(color_from_rgb(foreground));
    ui.set_badge_fill(color_from_rgb(fill));
    ui.set_badge_stroke(color_from_rgb(stroke));

    ui.set_file_created(document.file.created_display.clone().into());
    ui.set_file_modified(document.file.modified_display.clone().into());
    ui.set_file_accessed(document.file.accessed_display.clone().into());
    ui.set_file_size_detail(document.file.size_detail.clone().into());
    ui.set_file_type_detail(document.file.format_detail().into());

    ui.set_metadata_editable(document.metadata_editable);
    ui.set_custom_enabled(document.custom_enabled && document.metadata_editable);
    ui.set_custom_kinds_enabled(matches!(
        document.format,
        FormatKind::Docx | FormatKind::Xlsx | FormatKind::Pptx
    ));
    ui.set_common_count(document.fields.enabled_count(0..10) as i32);
    ui.set_common_card_count(document.fields.enabled_count(0..6) as i32);
    ui.set_extended_count(document.fields.enabled_count(10..16) as i32);
    ui.set_file_count(9);
    ui.set_last_saved(last_saved.into());

    let mut notices = Vec::new();
    if let Some(reason) = &document.read_only_reason {
        notices.push(reason.clone());
    }
    if let Some(notice) = &document.write_notice {
        notices.push(notice.message.clone());
    }
    if let Some(warning) = &document.warning {
        notices.push(warning.clone());
    }
    ui.set_notice_text(notices.join("  ").into());
    ui.set_notice_warning(
        document.read_only_reason.is_some()
            || document.write_notice.is_some()
            || document.warning.is_some(),
    );

    ui.set_attr_readonly(document.file.readonly);
    ui.set_attr_hidden(document.file.hidden);
    ui.set_attr_archive(document.file.archive);

    let status_options = options_with_current(
        &["草稿", "评审中", "已批准", "已归档"],
        document.fields.value(FieldSlot::Status),
    );
    let language_options = options_with_current(
        &[
            "简体中文 (zh-CN)",
            "English (en-US)",
            "日本語 (ja-JP)",
            "跟随系统",
            "未指定",
        ],
        document.fields.value(FieldSlot::Language),
    );
    ui.set_status_options(ModelRc::new(VecModel::from(status_options)));
    ui.set_language_options(ModelRc::new(VecModel::from(language_options)));
    ui.set_status_select(matches!(
        document.format,
        FormatKind::Docx
            | FormatKind::Xlsx
            | FormatKind::Pptx
            | FormatKind::Doc
            | FormatKind::Xls
            | FormatKind::Ppt
            | FormatKind::Pdf
    ));
    ui.set_language_select(matches!(
        document.format,
        FormatKind::Docx
            | FormatKind::Xlsx
            | FormatKind::Pptx
            | FormatKind::Doc
            | FormatKind::Xls
            | FormatKind::Ppt
            | FormatKind::Odt
            | FormatKind::Ods
            | FormatKind::Odp
            | FormatKind::Pdf
    ));

    let rows: Vec<CustomPropertyRow> = document
        .custom
        .iter()
        .map(|property| CustomPropertyRow {
            name: property.name.clone().into(),
            value: property.value.clone().into(),
            kind: property.kind as i32,
            kind_label: property.kind.label().into(),
        })
        .collect();
    custom_model.set_vec(rows);
    set_document_fields_ui(ui, &document.fields, document.metadata_editable);
}

fn set_document_fields_ui(ui: &AppWindow, fields: &FieldSet, metadata_editable: bool) {
    macro_rules! bind_field {
        ($slot:expr, $set_label:ident, $set_value:ident, $set_enabled:ident, $set_readonly:ident) => {{
            let field = fields.get($slot);
            ui.$set_label(field.label.clone().into());
            ui.$set_value(field.value.clone().into());
            ui.$set_enabled(field.enabled);
            ui.$set_readonly(field.read_only || !metadata_editable);
        }};
    }

    bind_field!(
        FieldSlot::Title,
        set_label0,
        set_value0,
        set_field0_enabled,
        set_field0_readonly
    );
    bind_field!(
        FieldSlot::Subject,
        set_label1,
        set_value1,
        set_field1_enabled,
        set_field1_readonly
    );
    bind_field!(
        FieldSlot::Author,
        set_label2,
        set_value2,
        set_field2_enabled,
        set_field2_readonly
    );
    bind_field!(
        FieldSlot::Category,
        set_label3,
        set_value3,
        set_field3_enabled,
        set_field3_readonly
    );
    bind_field!(
        FieldSlot::Keywords,
        set_label4,
        set_value4,
        set_field4_enabled,
        set_field4_readonly
    );
    bind_field!(
        FieldSlot::Comments,
        set_label5,
        set_value5,
        set_field5_enabled,
        set_field5_readonly
    );
    bind_field!(
        FieldSlot::Actor,
        set_label6,
        set_value6,
        set_field6_enabled,
        set_field6_readonly
    );
    bind_field!(
        FieldSlot::Version,
        set_label7,
        set_value7,
        set_field7_enabled,
        set_field7_readonly
    );
    bind_field!(
        FieldSlot::Created,
        set_label8,
        set_value8,
        set_field8_enabled,
        set_field8_readonly
    );
    bind_field!(
        FieldSlot::Modified,
        set_label9,
        set_value9,
        set_field9_enabled,
        set_field9_readonly
    );
    bind_field!(
        FieldSlot::Extended1,
        set_label10,
        set_value10,
        set_field10_enabled,
        set_field10_readonly
    );
    bind_field!(
        FieldSlot::Extended2,
        set_label11,
        set_value11,
        set_field11_enabled,
        set_field11_readonly
    );
    bind_field!(
        FieldSlot::Status,
        set_label12,
        set_value12,
        set_field12_enabled,
        set_field12_readonly
    );
    bind_field!(
        FieldSlot::Language,
        set_label13,
        set_value13,
        set_field13_enabled,
        set_field13_readonly
    );
    bind_field!(
        FieldSlot::Extended3,
        set_label14,
        set_value14,
        set_field14_enabled,
        set_field14_readonly
    );
    bind_field!(
        FieldSlot::Link,
        set_label15,
        set_value15,
        set_field15_enabled,
        set_field15_readonly
    );
}

#[cfg(windows)]
fn system_uses_dark_theme() -> bool {
    use std::ffi::c_void;
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};

    let subkey: Vec<u16> = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"
        .encode_utf16()
        .chain(Some(0))
        .collect();
    let value: Vec<u16> = "AppsUseLightTheme\0".encode_utf16().collect();
    let mut light_theme = 1u32;
    let mut size = std::mem::size_of::<u32>() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            &mut light_theme as *mut u32 as *mut c_void,
            &mut size,
        )
    };
    status == 0 && light_theme == 0
}

#[cfg(not(windows))]
fn system_uses_dark_theme() -> bool {
    false
}

#[cfg(windows)]
fn file_icon_for_path(path: &Path) -> Option<slint::Image> {
    use std::mem::size_of;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::{
        SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON, SHGFI_SHELLICONSIZE, SHGetFileInfoW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::DestroyIcon;

    let wide_path: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut file_info = SHFILEINFOW::default();
    let result = unsafe {
        SHGetFileInfoW(
            wide_path.as_ptr(),
            0,
            &mut file_info,
            size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_LARGEICON | SHGFI_SHELLICONSIZE,
        )
    };
    if result == 0 || file_info.hIcon.is_null() {
        return None;
    }

    let image = unsafe { icon_handle_to_image(file_info.hIcon) };
    unsafe {
        DestroyIcon(file_info.hIcon);
    }
    image
}

#[cfg(not(windows))]
fn file_icon_for_path(_path: &Path) -> Option<slint::Image> {
    None
}

#[cfg(windows)]
unsafe fn icon_handle_to_image(
    icon: windows_sys::Win32::UI::WindowsAndMessaging::HICON,
) -> Option<slint::Image> {
    use std::mem::size_of;
    use windows_sys::Win32::Graphics::Gdi::{
        BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC,
        DeleteObject, GetDIBits, GetObjectW, HGDIOBJ,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetIconInfo, ICONINFO};

    let mut icon_info = ICONINFO::default();
    if unsafe { GetIconInfo(icon, &mut icon_info) } == 0 {
        return None;
    }

    let image = (|| {
        if icon_info.hbmColor.is_null() {
            return None;
        }

        let mut bitmap = BITMAP::default();
        let bitmap_size = unsafe {
            GetObjectW(
                icon_info.hbmColor as HGDIOBJ,
                size_of::<BITMAP>() as i32,
                &mut bitmap as *mut BITMAP as *mut std::ffi::c_void,
            )
        };
        let width = bitmap.bmWidth;
        let height = bitmap.bmHeight;
        if bitmap_size == 0 || width <= 0 || height <= 0 || width > 4096 || height > 4096 {
            return None;
        }

        let dc = unsafe { CreateCompatibleDC(std::ptr::null_mut()) };
        if dc.is_null() {
            return None;
        }

        let mut color_info = BITMAPINFO::default();
        color_info.bmiHeader = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..Default::default()
        };
        let pixel_count = width as usize * height as usize;
        let mut bgra = vec![0u8; pixel_count * 4];
        let color_lines = unsafe {
            GetDIBits(
                dc,
                icon_info.hbmColor,
                0,
                height as u32,
                bgra.as_mut_ptr() as *mut std::ffi::c_void,
                &mut color_info,
                DIB_RGB_COLORS,
            )
        };

        let mask_stride = (width as usize).div_ceil(32) * 4;
        let mut mask_info = color_info;
        mask_info.bmiHeader.biBitCount = 1;
        let mut mask = vec![0u8; mask_stride * height as usize];
        let mask_lines = if icon_info.hbmMask.is_null() {
            0
        } else {
            unsafe {
                GetDIBits(
                    dc,
                    icon_info.hbmMask,
                    0,
                    height as u32,
                    mask.as_mut_ptr() as *mut std::ffi::c_void,
                    &mut mask_info,
                    DIB_RGB_COLORS,
                )
            }
        };

        unsafe {
            DeleteDC(dc);
        }

        if color_lines == 0 {
            return None;
        }

        let has_alpha = bgra.chunks_exact(4).any(|pixel| pixel[3] != 0);
        let mut buffer =
            slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(width as u32, height as u32);
        let target = buffer.make_mut_slice();

        for y in 0..height as usize {
            let source_row = height as usize - 1 - y;
            for x in 0..width as usize {
                let source_index = (source_row * width as usize + x) * 4;
                let mask_opaque = if mask_lines > 0 {
                    let byte = mask[source_row * mask_stride + x / 8];
                    byte & (0x80 >> (x % 8)) == 0
                } else {
                    true
                };
                let color_alpha = bgra[source_index + 3];
                let alpha = if has_alpha {
                    if color_alpha == 0 && mask_opaque {
                        255
                    } else {
                        color_alpha
                    }
                } else if mask_opaque {
                    255
                } else {
                    0
                };
                target[y * width as usize + x] = slint::Rgba8Pixel {
                    r: bgra[source_index + 2],
                    g: bgra[source_index + 1],
                    b: bgra[source_index],
                    a: alpha,
                };
            }
        }

        Some(slint::Image::from_rgba8(buffer))
    })();

    if !icon_info.hbmColor.is_null() {
        unsafe {
            DeleteObject(icon_info.hbmColor as HGDIOBJ);
        }
    }
    if !icon_info.hbmMask.is_null() {
        unsafe {
            DeleteObject(icon_info.hbmMask as HGDIOBJ);
        }
    }

    image
}
