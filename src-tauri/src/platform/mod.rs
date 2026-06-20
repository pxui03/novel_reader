pub mod credentials;

pub fn init() -> tauri::plugin::TauriPlugin<tauri::Wry> {
    credentials::init()
}
