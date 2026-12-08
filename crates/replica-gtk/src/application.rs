use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::gio;
use gtk::glib;
use gtk::prelude::ApplicationExtManual;

use crate::window::ReplicaWindow;

const APP_ID: &str = "io.github.sk_palani.Replica";

mod imp {
    use super::*;

    #[derive(Debug, Default)]
    pub struct ReplicaApplication;

    #[glib::object_subclass]
    impl ObjectSubclass for ReplicaApplication {
        const NAME: &'static str = "ReplicaApplication";
        type Type = super::ReplicaApplication;
        type ParentType = adw::Application;
    }

    impl ObjectImpl for ReplicaApplication {}

    impl ApplicationImpl for ReplicaApplication {
        fn activate(&self) {
            let app = self.obj();
            let window = app
                .active_window()
                .unwrap_or_else(|| ReplicaWindow::new(app.upcast_ref()).upcast());
            window.present();
        }
    }

    impl GtkApplicationImpl for ReplicaApplication {}
    impl AdwApplicationImpl for ReplicaApplication {}
}

glib::wrapper! {
    pub struct ReplicaApplication(ObjectSubclass<imp::ReplicaApplication>)
        @extends gio::Application, gtk::Application, adw::Application,
        @implements gio::ActionGroup, gio::ActionMap;
}

impl ReplicaApplication {
    pub fn new() -> Self {
        glib::Object::builder()
            .property("application-id", APP_ID)
            .build()
    }

    pub fn run(&self) -> glib::ExitCode {
        ApplicationExtManual::run(self)
    }
}

impl Default for ReplicaApplication {
    fn default() -> Self {
        Self::new()
    }
}
