use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::gio;
use gtk::glib;
use gtk::prelude::ApplicationExtManual;

use crate::window::WinnowWindow;

const APP_ID: &str = "io.github.sk_palani.Winnow";

mod imp {
    use super::*;

    #[derive(Debug, Default)]
    pub struct WinnowApplication;

    #[glib::object_subclass]
    impl ObjectSubclass for WinnowApplication {
        const NAME: &'static str = "WinnowApplication";
        type Type = super::WinnowApplication;
        type ParentType = adw::Application;
    }

    impl ObjectImpl for WinnowApplication {}

    impl ApplicationImpl for WinnowApplication {
        fn activate(&self) {
            let app = self.obj();
            let window = app
                .active_window()
                .unwrap_or_else(|| WinnowWindow::new(app.upcast_ref()).upcast());
            window.present();
        }
    }

    impl GtkApplicationImpl for WinnowApplication {}
    impl AdwApplicationImpl for WinnowApplication {}
}

glib::wrapper! {
    pub struct WinnowApplication(ObjectSubclass<imp::WinnowApplication>)
        @extends gio::Application, gtk::Application, adw::Application,
        @implements gio::ActionGroup, gio::ActionMap;
}

impl WinnowApplication {
    pub fn new() -> Self {
        glib::Object::builder()
            .property("application-id", APP_ID)
            .build()
    }

    pub fn run(&self) -> glib::ExitCode {
        ApplicationExtManual::run(self)
    }
}

impl Default for WinnowApplication {
    fn default() -> Self {
        Self::new()
    }
}
