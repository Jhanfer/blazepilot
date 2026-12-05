// Copyright 2026 Jhanfer
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//     http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.

use crate::core::files::blaze_motor::motor_structs::{FileLoadingMessage, RecursiveMessages};
use crate::core::system::extended_info::extended_info_manager::ExtendedInfoMessages;
use crate::core::system::sizer_manager::manager::SizerMessages;
use crate::ui::icons_cache::thumbnails::thumbnails_manager::ThumbnailMessages;
use crate::ui::task_manager::tasks::TaskMessage;
use crossbeam_channel::unbounded;
use crossbeam_channel::{Receiver, SendError, Sender};
use dashmap::DashMap;
use once_cell::sync::Lazy;
use parking_lot::RwLock;
use std::cell::Cell;
use std::sync::{Arc, OnceLock};
use tracing::{info, warn};
use uuid::Uuid;

use crate::core::runtime::bus_macros::*;
use crate::core::runtime::bus_structs::*;

//Inicializador del par de canales
pub struct ChannelPair<M> {
    pub sender: Sender<M>,
    pub receiver: Receiver<M>,
}

impl<M> ChannelPair<M> {
    pub fn new() -> Self {
        let (sender, receiver) = unbounded();
        Self { sender, receiver }
    }
}

pub struct ChannelGroup {
    pub file: ChannelPair<FileLoadingMessage>,
    pub task: ChannelPair<TaskMessage>,
    pub recursive: ChannelPair<RecursiveMessages>,
    pub ui: ChannelPair<UiEvent>,
    pub fileops: ChannelPair<FileOperation>,
    pub sizer: ChannelPair<SizerMessages>,
    pub extended: ChannelPair<ExtendedInfoMessages>,
    pub thumbnails: ChannelPair<ThumbnailMessages>,

    pub notifier: Arc<dyn Fn() + Send + Sync>,
}

impl ChannelGroup {
    pub fn new() -> Self {
        Self {
            file: ChannelPair::new(),
            task: ChannelPair::new(),
            recursive: ChannelPair::new(),
            ui: ChannelPair::new(),
            fileops: ChannelPair::new(),
            sizer: ChannelPair::new(),
            extended: ChannelPair::new(),
            thumbnails: ChannelPair::new(),
            notifier: redraw_notifier(),
        }
    }
}

static REDRAW_NOTIFIER: OnceLock<Arc<dyn Fn() + Send + Sync>> = OnceLock::new();

pub fn set_redraw_notifier(f: Arc<dyn Fn() + Send + Sync>) {
    let _ = REDRAW_NOTIFIER.set(f);
}

fn redraw_notifier() -> Arc<dyn Fn() + Send + Sync> {
    REDRAW_NOTIFIER
        .get()
        .cloned()
        .unwrap_or_else(|| Arc::new(|| {}))
}

pub struct EventBus {
    pub tabs: DashMap<Uuid, ChannelGroup>,
}

static EVENT_BUS: Lazy<EventBus> = Lazy::new(|| EventBus {
    tabs: DashMap::new(),
});

pub fn with_event_bus<R>(f: impl FnOnce(&EventBus) -> R) -> R {
    f(&EVENT_BUS)
}

thread_local! {
    static ACTIVE_TAB_ID: Cell<Uuid> = const { Cell::new(Uuid::nil()) };
}

static ACTIVE_TAB: Lazy<RwLock<Uuid>> = Lazy::new(|| RwLock::new(Uuid::nil()));

pub fn active_tab_id() -> Uuid {
    *ACTIVE_TAB.read()
}

pub fn set_active_tab(id: Uuid) {
    *ACTIVE_TAB.write() = id;
    ACTIVE_TAB_ID.with(|c| c.set(id));
}

tokio::task_local! {
    static TASK_TAB_ID: Uuid;
}

#[derive(Clone)]
pub struct Dispatcher {
    pub tab_id: Uuid,
}

impl Dispatcher {
    pub fn current() -> Self {
        let tab_id = TASK_TAB_ID
            .try_with(|id| *id)
            .unwrap_or_else(|_| active_tab_id());

        Self { tab_id }
    }

    pub fn _spawn_for_tab<F>(tab_id: Uuid, future: F) -> tokio::task::JoinHandle<F::Output>
    where
        F: std::future::Future + Send + 'static,
        F::Output: Send + 'static,
    {
        tokio::spawn(TASK_TAB_ID.scope(tab_id, future))
    }

    pub fn send<M: Routable>(&self, msg: M) -> Result<(), SendError<M>> {
        let Some(group) = EVENT_BUS.tabs.get(&self.tab_id) else {
            warn!(
                "Error en send: No se ha encontrado 'ChannelGroup' con esta id: {}",
                self.tab_id
            );
            return Err(SendError(msg));
        };
        let res = M::sender(&group).send(msg);
        if res.is_ok() {
            (group.notifier)();
        }
        if res.is_err() {
            warn!("Error en send: {:?}", res);
        }
        res
    }
}

impl EventBus {
    pub fn create_tab(&self, tab_id: Uuid) {
        self.tabs.insert(tab_id, ChannelGroup::new());
    }

    pub fn remove_tab(&self, tab_id: Uuid) {
        match self.tabs.remove(&tab_id) {
            Some((_, group)) => {
                drop(group);
                info!("Tab {} eliminada", tab_id);
            }
            _ => {
                warn!("Intento de eliminar una tab inexistente {}", tab_id);
            }
        }
    }

    pub fn dispatcher(&self, tab_id: Uuid) -> Dispatcher {
        Dispatcher { tab_id }
    }

    pub fn drain<M, F>(&self, tab_id: Uuid, mut processor: F) -> bool
    where
        M: Routable,
        F: FnMut(M) -> bool,
    {
        let mut any = false;
        if let Some(group) = self.tabs.get(&tab_id) {
            let rx = M::receiver(&group);
            while let Ok(msg) = rx.try_recv() {
                if processor(msg) {
                    any = true;
                }
            }
        }
        any
    }
}
