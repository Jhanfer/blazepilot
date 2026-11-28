use crate::core::bootstrap::quick_access_manager::platform::structs::QuickLinks;
use crate::core::files::blaze_motor::motor_structs::FileEntry;
use crate::core::system::fileopener_module::platform::risk::{OpenIntent, Verdict};
use crate::core::system::updater::updater_manager::UpdateMessages;
use crate::ui::image_preview::image_preview_handler::ImagePreviewState;
use egui::Color32;
use file_id::FileId;
use std::path::Path;
use std::sync::Arc;
use uuid::Uuid;

#[derive(Debug)]
pub enum FileOperation {
    Move {
        sources: Vec<Arc<Path>>,
        dest: Arc<Path>,
    },

    PasteCut {
        sources: Vec<Arc<Path>>,
        final_targets: Vec<Arc<Path>>,
    },

    PasteCopy {
        final_targets: Vec<Arc<Path>>,
    },

    Rename {
        original_path: Arc<Path>,
        new_path: Arc<Path>,
    },

    Trash {
        files: Vec<(Box<str>, Arc<Path>)>,
    },

    CreateDir {
        path: Arc<Path>,
    },

    CreateFile {
        path: Arc<Path>,
    },

    Update,
    UpdateDirSize {
        full_path: Arc<Path>,
        size: u64,
        tab_id: Uuid,
    },
    RestoreDeletedFiles {
        file_names: Vec<String>,
    },
    ExtendedInfoReady {
        full_path: Arc<Path>,
    },

    ExtractHere {
        entry: Arc<FileEntry>,
        dest_dir: Arc<Path>,
    },

    NavigateTo(Arc<Path>),
    OpenFileByPath {
        path: Arc<Path>,
        intent: OpenIntent,
    },
}

#[derive(Debug)]
pub enum SureTo {
    SureToMove {
        files: Vec<(Box<str>, Arc<Path>)>,
        dest: Arc<Path>,
    },
    SureToDelete {
        files: Vec<(Box<str>, Arc<Path>)>,
        tab_id: Uuid,
    },
}

#[derive(Debug)]
pub enum FileConflict {
    AlreadyExist { name: String, path: Arc<Path> },
}

pub enum UiEvent {
    OpenWithSelector {
        path: Arc<Path>,
    },

    ThumbnailReady {
        full_path: Arc<Path>,
    },

    ShowImagePvw {
        pvw: Option<Box<ImagePreviewState>>,
    },

    SureTo(SureTo),

    UpdateMessages(Box<UpdateMessages>),

    FileConflict(Box<FileConflict>),

    ShowError(Box<str>),

    OpenerNeedsConfirmation {
        path: Arc<Path>,
        verdict: Verdict,
    },

    ShowGeneric {
        title: Box<str>,
        message: Box<str>,
    },

    ShowFolderColorSelector {
        folder_id: FileId,
    },

    ShowWantToInstall,

    OpenConfigs,

    QuickTagEvent(QuickTagEvent),

    WantToDownload {
        mime: Box<str>,
        url: Box<str>,
        cwd: Arc<Path>,
    },

    OpenMediaPlayer {
        media_path: Arc<Path>,
        media_name: Box<str>,
        is_audio_only: bool,
    },
}

pub enum QuickTagEvent {
    CreateNewTag {
        title: String,
        temp_color: Color32,
    },
    AddQuickLinkToTag {
        quicks: Vec<QuickLinks>,
    },
    EditCurrentTag {
        id: Uuid,
        title: String,
        temp_color: Color32,
    },
    DeleteCurrentTag {
        title: Box<str>,
        id: Uuid,
    },

    DeleteQuickLink {
        tag_id: Uuid,
        quick_title: Box<str>,
        quick_id: Uuid,
    },

    EditCurrentQuickLink {
        tag_id: Uuid,
        quick_id: Uuid,
        title: String,
        temp_color: Color32,
    },
}
