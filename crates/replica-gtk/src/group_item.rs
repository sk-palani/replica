//! Lightweight list model item for the virtualised identical-results sidebar.

use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

mod imp {
    use super::*;
    use std::cell::{Cell, RefCell};

    #[derive(Default, glib::Properties)]
    #[properties(wrapper_type = super::GroupItem)]
    pub struct GroupItem {
        #[property(get, set, construct)]
        pub index: Cell<u32>,
        #[property(get, set, construct)]
        pub title: RefCell<String>,
        #[property(get, set)]
        pub subtitle: RefCell<String>,
        /// Path used only for cheap extension-based icon guessing in the factory.
        #[property(get, set, construct)]
        pub icon_path: RefCell<String>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GroupItem {
        const NAME: &'static str = "ReplicaGroupItem";
        type Type = super::GroupItem;
    }

    #[glib::derived_properties]
    impl ObjectImpl for GroupItem {}
}

glib::wrapper! {
    pub struct GroupItem(ObjectSubclass<imp::GroupItem>);
}

impl GroupItem {
    pub fn new(index: u32, title: &str, subtitle: &str, icon_path: &str) -> Self {
        glib::Object::builder()
            .property("index", index)
            .property("title", title)
            .property("subtitle", subtitle)
            .property("icon-path", icon_path)
            .build()
    }
}
