//! Static [`AppRegistry`] assembling all the independent io-local application crates
//! (`HubApp`, `NavApp`, `MusicApp`, `SettingsApp`, `DashboardApp`, `HostedAppHost`, `PrompterApp`) with zero dynamic dispatch
//! and minimal stack footprint on Cortex-M55.

use core::mem::MaybeUninit;

use io_local_anim::DefaultAnimBank;
use io_local_app_dashboard::DashboardApp;
use io_local_app_hosted::HostedAppHost;
use io_local_app_hub::HubApp;
use io_local_app_music::MusicApp;
use io_local_app_nav::NavApp;
use io_local_app_prompter::PrompterApp;
use io_local_app_sdk::{
    AppCapabilities, AppId, AppInput, AppRegistry, HoldUse, IoLocalApp, ShellCmdQueue, SystemSnapshot,
};
use io_local_app_settings::SettingsApp;
use io_local_protocol::AppPayload;
use io_local_ui::{HitTable, RenderBackend, StateHasher, StereoPainter};

/// Complete io-local application suite implementing [`AppRegistry`].
pub struct IoLocalAppSet {
    pub hub: HubApp,
    pub nav: NavApp,
    pub music: MusicApp,
    pub settings: SettingsApp,
    dashboard: DashboardApp,
    pub hosted: HostedAppHost,
    pub prompter: PrompterApp,
}

impl Default for IoLocalAppSet {
    fn default() -> Self {
        Self::new()
    }
}

impl IoLocalAppSet {
    /// Construct a fresh [`IoLocalAppSet`] with all the built-in OS applications initialized
    /// (`NavApp` and `MusicApp` start in honest standby mode until live Companion
    /// packets arrive).
    pub fn new() -> Self {
        Self {
            hub: HubApp::new(),
            nav: NavApp::new_standby(),
            music: MusicApp::new_standby(),
            settings: SettingsApp::new(),
            dashboard: DashboardApp::new(),
            hosted: HostedAppHost::new(),
            prompter: PrompterApp::new(),
        }
    }

    /// Initialize an [`IoLocalAppSet`] field-by-field directly into static `.bss` storage
    /// so the 32 KiB Cortex-M55 stack never holds the full ~12 KiB aggregate at once.
    pub fn init_in_place(slot: &mut MaybeUninit<Self>) -> &mut Self {
        let ptr = slot.as_mut_ptr();
        unsafe {
            core::ptr::addr_of_mut!((*ptr).hub).write(HubApp::new());
            core::ptr::addr_of_mut!((*ptr).nav).write(NavApp::new_standby());
            core::ptr::addr_of_mut!((*ptr).music).write(MusicApp::new_standby());
            core::ptr::addr_of_mut!((*ptr).settings).write(SettingsApp::new());
            core::ptr::addr_of_mut!((*ptr).dashboard).write(DashboardApp::new());
            core::ptr::addr_of_mut!((*ptr).hosted).write(HostedAppHost::new());
            core::ptr::addr_of_mut!((*ptr).prompter).write(const { PrompterApp::new() });
            slot.assume_init_mut()
        }
    }
}

impl AppRegistry for IoLocalAppSet {
    #[inline]
    fn stays_awake(&self, id: AppId) -> bool {
        match id {
            AppId::Dashboard => self.dashboard.stays_awake(),
            AppId::Prompter => self.prompter.stays_awake(),
            AppId::Nav => self.nav.stays_awake(),
            _ => false,
        }
    }

    #[inline]
    fn go_home(&mut self, id: AppId, sys: &SystemSnapshot, cmds: &mut ShellCmdQueue) -> bool {
        id == AppId::Dashboard && self.dashboard.go_home(sys, cmds)
    }

    fn held(&mut self, id: AppId) -> bool {
        match id {
            AppId::Dashboard => self.dashboard.held(),
            AppId::Nav => self.nav.held(),
            _ => false,
        }
    }

    fn hold_use(&self, id: AppId) -> HoldUse {
        match id {
            AppId::Dashboard => self.dashboard.hold_use(),
            _ => HoldUse::Sleep,
        }
    }

    fn takes_mark(&self, id: AppId) -> bool {
        id == AppId::Dashboard && self.dashboard.takes_mark()
    }

    fn map_page(&self, id: AppId) -> u8 {
        match id {
            AppId::Nav => self.nav.map_page(),
            AppId::Dashboard if self.dashboard.drives() => 3,
            _ => 0,
        }
    }

    fn press_stays(&self, id: AppId, sys: &SystemSnapshot) -> bool {
        match id {
            AppId::Hub => self.hub.press_stays(sys),
            AppId::Nav => self.nav.press_stays(sys),
            AppId::Music => self.music.press_stays(sys),
            AppId::Settings => self.settings.press_stays(sys),
            AppId::Dashboard => self.dashboard.press_stays(sys),
            AppId::Hosted => self.hosted.press_stays(sys),
            AppId::Prompter => self.prompter.press_stays(sys),
        }
    }

    fn undo_press(&mut self, id: AppId) {
        match id {
            AppId::Hub => self.hub.undo_press(),
            AppId::Nav => self.nav.undo_press(),
            AppId::Music => self.music.undo_press(),
            AppId::Settings => self.settings.undo_press(),
            AppId::Dashboard => self.dashboard.undo_press(),
            AppId::Hosted => self.hosted.undo_press(),
            AppId::Prompter => self.prompter.undo_press(),
        }
    }

    #[inline]
    fn capabilities(&self, id: AppId) -> AppCapabilities {
        match id {
            AppId::Hub => self.hub.capabilities(),
            AppId::Nav => self.nav.capabilities(),
            AppId::Music => self.music.capabilities(),
            AppId::Settings => self.settings.capabilities(),
            AppId::Dashboard => self.dashboard.capabilities(),
            AppId::Hosted => self.hosted.capabilities(),
            AppId::Prompter => self.prompter.capabilities(),
        }
    }

    #[inline]
    fn look_in_ms(&self, id: AppId) -> Option<u32> {
        match id {
            AppId::Hosted => self.hosted.look_in_ms(),
            AppId::Prompter => self.prompter.look_in_ms(),
            AppId::Dashboard => self.dashboard.look_in_ms(),
            AppId::Music => self.music.look_in_ms(),
            AppId::Nav => self.nav.look_in_ms(),
            _ => None,
        }
    }

    #[inline]
    fn on_enter(&mut self, id: AppId, sys: &SystemSnapshot) {
        match id {
            AppId::Hub => self.hub.on_enter(sys),
            AppId::Nav => self.nav.on_enter(sys),
            AppId::Music => self.music.on_enter(sys),
            AppId::Settings => self.settings.on_enter(sys),
            AppId::Dashboard => self.dashboard.on_enter(sys),
            AppId::Hosted => self.hosted.on_enter(sys),
            AppId::Prompter => self.prompter.on_enter(sys),
        }
    }

    #[inline]
    fn on_exit(&mut self, id: AppId) {
        match id {
            AppId::Hub => self.hub.on_exit(),
            AppId::Nav => self.nav.on_exit(),
            AppId::Music => self.music.on_exit(),
            AppId::Settings => self.settings.on_exit(),
            AppId::Dashboard => self.dashboard.on_exit(),
            AppId::Hosted => self.hosted.on_exit(),
            AppId::Prompter => self.prompter.on_exit(),
        }
    }

    #[inline]
    fn on_input(
        &mut self,
        id: AppId,
        input: AppInput,
        sys: &SystemSnapshot,
        anim: &mut DefaultAnimBank,
        cmds: &mut ShellCmdQueue,
    ) {
        match id {
            AppId::Hub => self.hub.on_input(input, sys, anim, cmds),
            AppId::Nav => self.nav.on_input(input, sys, anim, cmds),
            AppId::Music => self.music.on_input(input, sys, anim, cmds),
            AppId::Settings => self.settings.on_input(input, sys, anim, cmds),
            AppId::Dashboard => self.dashboard.on_input(input, sys, anim, cmds),
            AppId::Hosted => self.hosted.on_input(input, sys, anim, cmds),
            AppId::Prompter => self.prompter.on_input(input, sys, anim, cmds),
        }
    }

    #[inline]
    fn on_protocol(
        &mut self,
        payload: &AppPayload,
        sys: &SystemSnapshot,
        cmds: &mut ShellCmdQueue,
    ) {
        match payload {
            AppPayload::Music(_) => self.music.on_protocol(payload, sys, cmds),
            AppPayload::Hosted(_) => self.hosted.on_protocol(payload, sys, cmds),
            AppPayload::Prompter(_) => self.prompter.on_protocol(payload, sys, cmds),
        }
    }

    #[inline]
    fn tick(
        &mut self,
        id: AppId,
        dt_s: f32,
        sys: &SystemSnapshot,
        anim: &mut DefaultAnimBank,
        cmds: &mut ShellCmdQueue,
    ) {
        match id {
            AppId::Hub => self.hub.tick(dt_s, sys, anim, cmds),
            AppId::Nav => self.nav.tick(dt_s, sys, anim, cmds),
            AppId::Music => self.music.tick(dt_s, sys, anim, cmds),
            AppId::Settings => self.settings.tick(dt_s, sys, anim, cmds),
            AppId::Dashboard => self.dashboard.tick(dt_s, sys, anim, cmds),
            AppId::Hosted => self.hosted.tick(dt_s, sys, anim, cmds),
            AppId::Prompter => self.prompter.tick(dt_s, sys, anim, cmds),
        }
    }

    #[inline]
    fn state_hash(&self, id: AppId, hasher: &mut StateHasher) {
        match id {
            AppId::Hub => self.hub.state_hash(hasher),
            AppId::Nav => self.nav.state_hash(hasher),
            AppId::Music => self.music.state_hash(hasher),
            AppId::Settings => self.settings.state_hash(hasher),
            AppId::Dashboard => self.dashboard.state_hash(hasher),
            AppId::Hosted => self.hosted.state_hash(hasher),
            AppId::Prompter => self.prompter.state_hash(hasher),
        }
    }

    #[inline]
    fn render<B: RenderBackend>(
        &mut self,
        id: AppId,
        painter: &mut StereoPainter<'_, B>,
        sys: &SystemSnapshot,
        anim: &mut DefaultAnimBank,
        hits: &mut HitTable<32>,
    ) {
        match id {
            AppId::Hub => self.hub.render(painter, sys, anim, hits),
            AppId::Nav => self.nav.render(painter, sys, anim, hits),
            AppId::Music => self.music.render(painter, sys, anim, hits),
            AppId::Settings => self.settings.render(painter, sys, anim, hits),
            AppId::Dashboard => self.dashboard.render(painter, sys, anim, hits),
            AppId::Hosted => self.hosted.render(painter, sys, anim, hits),
            AppId::Prompter => self.prompter.render(painter, sys, anim, hits),
        }
    }
}
