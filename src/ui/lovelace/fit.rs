// SPDX-License-Identifier: GPL-3.0-only
//! Size helpers that make dashboards behave like Home Assistant's CSS:
//! - [`Fit`]: holds a card so that it never asks for more width than the page has (a card's
//!   content is clipped instead of pushing the whole page off the screen), optionally with a fixed
//!   height (a section card's rows) or square (a grid card's `square` cells);
//! - [`ScaledIcon`]: an icon that is a share of its width, like the button card's icon (40 % of
//!   the card's width, never taller than the room it has);
//! - [`ButtonCard`]: the button card's layout (hui-button-card's flex column).

use std::cell::{Cell, RefCell};

use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Fit {
        /// A fixed height in px (0: the child's own).
        pub fixed: Cell<i32>,
        /// Height as a share of the width (1: square), 0: the child's own.
        pub ratio: Cell<f64>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Fit {
        const NAME: &'static str = "HcFit";
        type Type = super::Fit;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for Fit {
        fn constructed(&self) {
            self.parent_constructed();
            self.obj().set_overflow(gtk::Overflow::Hidden);
        }
        fn dispose(&self) {
            while let Some(c) = self.obj().first_child() {
                c.unparent();
            }
        }
    }

    impl WidgetImpl for Fit {
        fn request_mode(&self) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }

        fn measure(&self, o: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            let Some(c) = self.obj().first_child().filter(|c| c.should_layout()) else { return (0, 0, -1, -1) };
            if o == gtk::Orientation::Horizontal {
                let (_, nat, _, _) = c.measure(o, -1);
                // Never wider than the page: the content is clipped instead.
                return (0, nat, -1, -1);
            }
            let fixed = self.fixed.get();
            if fixed > 0 {
                return (fixed, fixed, -1, -1);
            }
            let cmin_w = c.measure(gtk::Orientation::Horizontal, -1).0;
            // Without a width: the height at the smallest width (GTK's height-for-width contract).
            let w = if for_size < 0 { cmin_w } else { for_size.max(cmin_w) };
            if self.ratio.get() > 0.0 {
                let side = ((if for_size < 0 { w } else { for_size }) as f64 * self.ratio.get()).round() as i32;
                return (side, side, -1, -1);
            }
            let (min, nat, _, _) = c.measure(o, w);
            (min, nat, -1, -1)
        }

        fn size_allocate(&self, width: i32, height: i32, _baseline: i32) {
            let Some(c) = self.obj().first_child().filter(|c| c.should_layout()) else { return };
            let cw = width.max(c.measure(gtk::Orientation::Horizontal, -1).0);
            // Taller content than a fixed height is clipped at the bottom, as Home Assistant's are.
            let (cmin_h, cnat_h, _, _) = c.measure(gtk::Orientation::Vertical, cw);
            let ch = height.max(cmin_h);
            // A card that doesn't stretch (a tile in a square grid cell) keeps its own height.
            match c.valign() {
                gtk::Align::Start => c.allocate(cw, cnat_h.max(cmin_h).min(ch), -1, None),
                gtk::Align::Center => {
                    let h = cnat_h.max(cmin_h).min(ch);
                    c.allocate(cw, h, -1, Some(gtk::gsk::Transform::new().translate(&gtk::graphene::Point::new(0.0, ((ch - h) / 2) as f32))));
                }
                _ => c.allocate(cw, ch, -1, None),
            }
        }

        fn compute_expand(&self, h: &mut bool, v: &mut bool) {
            if let Some(c) = self.obj().first_child() {
                *h = c.compute_expand(gtk::Orientation::Horizontal);
                *v = c.compute_expand(gtk::Orientation::Vertical);
            }
        }
    }

    /// A card in a section grid: where it is and how tall (Some: fixed rows, in px).
    pub struct Item {
        pub w: gtk::Widget,
        pub col: i32,
        pub row: i32,
        pub cols: i32,
        pub rows: i32,
        pub fixed: Option<i32>,
    }

    #[derive(Default)]
    pub struct SectionGrid {
        pub items: RefCell<Vec<Item>>,
        pub row_gap: Cell<i32>,
        pub col_gap: Cell<i32>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for SectionGrid {
        const NAME: &'static str = "HcSectionGrid";
        type Type = super::SectionGrid;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for SectionGrid {
        fn dispose(&self) {
            for it in self.items.borrow_mut().drain(..) {
                it.w.unparent();
            }
        }
    }

    impl SectionGrid {
        fn col_width(&self, width: i32) -> f64 {
            ((width - 11 * self.col_gap.get()).max(0)) as f64 / 12.0
        }

        fn item_width(&self, width: i32, it: &Item) -> i32 {
            (self.col_width(width) * it.cols as f64 + ((it.cols - 1) * self.col_gap.get()) as f64).floor() as i32
        }

        /// CSS grid's row sizing (grid-auto-rows: auto): rows as tall as their one-row cards, then
        /// cards spanning several rows add what they still need, shared out over their rows.
        pub fn rows(&self, width: i32) -> (Vec<i32>, Vec<i32>) {
            let items = self.items.borrow();
            let n = items.iter().map(|i| i.row + i.rows).max().unwrap_or(0).max(0) as usize;
            let gap = self.row_gap.get();
            let heights: Vec<i32> = items
                .iter()
                .map(|it| {
                    if !it.w.should_layout() {
                        return 0;
                    }
                    let w = self.item_width(width, it);
                    let m = it.w.measure(gtk::Orientation::Vertical, w);
                    it.fixed.unwrap_or(m.1.max(m.0))
                })
                .collect();
            let mut rows = vec![0i32; n];
            for (it, h) in items.iter().zip(&heights) {
                if it.rows == 1 && it.w.should_layout() {
                    let r = it.row as usize;
                    rows[r] = rows[r].max(*h);
                }
            }
            let mut order: Vec<usize> = (0..items.len()).filter(|i| items[*i].rows > 1 && items[*i].w.should_layout()).collect();
            order.sort_by_key(|i| items[*i].rows);
            for i in order {
                let it = &items[i];
                let (a, b) = (it.row as usize, (it.row + it.rows) as usize);
                let have: i32 = rows[a..b].iter().sum::<i32>() + gap * (it.rows - 1);
                if heights[i] > have {
                    let extra = heights[i] - have;
                    let each = extra / it.rows;
                    for (k, r) in rows[a..b].iter_mut().enumerate() {
                        *r += each + if (k as i32) < extra % it.rows { 1 } else { 0 };
                    }
                }
            }
            (rows, heights)
        }
    }

    impl WidgetImpl for SectionGrid {
        fn request_mode(&self) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }

        fn measure(&self, o: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            if o == gtk::Orientation::Horizontal {
                return (0, 344, -1, -1);
            }
            let width = if for_size < 0 { 344 } else { for_size };
            let (rows, _) = self.rows(width);
            let used: Vec<i32> = rows.iter().copied().filter(|r| *r > 0).collect();
            let h = used.iter().sum::<i32>() + self.row_gap.get() * (used.len() as i32 - 1).max(0);
            (h, h, -1, -1)
        }

        fn size_allocate(&self, width: i32, _height: i32, _baseline: i32) {
            let (rows, heights) = self.rows(width);
            let gap = self.row_gap.get();
            // Empty rows (every card in them hidden) take no room, nor their gap.
            let mut tops = vec![0i32; rows.len() + 1];
            let mut y = 0;
            for (i, r) in rows.iter().enumerate() {
                tops[i] = y;
                if *r > 0 {
                    y += r + gap;
                }
            }
            tops[rows.len()] = y;
            let cw = self.col_width(width);
            for (it, h) in self.items.borrow().iter().zip(heights) {
                if !it.w.should_layout() {
                    continue;
                }
                let x = (cw * it.col as f64 + (it.col * self.col_gap.get()) as f64).round() as i32;
                let w = self.item_width(width, it);
                let span: i32 = rows[it.row as usize..(it.row + it.rows) as usize].iter().sum::<i32>() + gap * (it.rows - 1);
                let ht = if it.fixed.is_some() { h } else { span.max(h) };
                let t = gtk::gsk::Transform::new().translate(&gtk::graphene::Point::new(x as f32, tops[it.row as usize] as f32));
                it.w.allocate(w, ht, -1, Some(t));
            }
        }

        fn snapshot(&self, s: &gtk::Snapshot) {
            for it in self.items.borrow().iter() {
                self.obj().snapshot_child(&it.w, s);
            }
        }
    }

    #[derive(Default)]
    pub struct ScaledIcon {
        pub name: RefCell<Option<String>>,
        /// A share of the width (0.4: the button card).
        pub share: Cell<f64>,
        /// A fixed size in px (the card's icon_height), 0: the share.
        pub fixed: Cell<i32>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for ScaledIcon {
        const NAME: &'static str = "HcScaledIcon";
        type Type = super::ScaledIcon;
        type ParentType = gtk::Widget;

        fn class_init(klass: &mut Self::Class) {
            // Styled like an icon (its colour comes from the same rules).
            klass.set_css_name("image");
        }
    }

    impl ObjectImpl for ScaledIcon {}

    impl ScaledIcon {
        pub fn side(&self, w: i32, h: i32) -> i32 {
            let want = if self.fixed.get() > 0 { self.fixed.get() } else { (w as f64 * self.share.get()).round() as i32 };
            want.min(h).max(0)
        }
    }

    impl WidgetImpl for ScaledIcon {
        fn request_mode(&self) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }

        fn measure(&self, o: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            let fixed = self.fixed.get();
            if o == gtk::Orientation::Horizontal {
                return if fixed > 0 { (fixed.min(24), fixed, -1, -1) } else { (16, 48, -1, -1) };
            }
            let nat = if fixed > 0 {
                fixed
            } else if for_size < 0 {
                48
            } else {
                (for_size as f64 * self.share.get()).round() as i32
            };
            (0, nat.max(16), -1, -1)
        }

        fn snapshot(&self, s: &gtk::Snapshot) {
            let obj = self.obj();
            let Some(name) = self.name.borrow().clone() else { return };
            let (w, h) = (obj.width(), obj.height());
            let side = self.side(w, h);
            if side < 4 {
                return;
            }
            let theme = gtk::IconTheme::for_display(&obj.display());
            let icon = theme.lookup_icon(&name, &[], side, obj.scale_factor(), obj.direction(), gtk::IconLookupFlags::FORCE_SYMBOLIC);
            s.save();
            s.translate(&gtk::graphene::Point::new(((w - side) / 2) as f32, ((h - side) / 2) as f32));
            icon.snapshot_symbolic(s, side as f64, side as f64, &[obj.color()]);
            s.restore();
        }
    }

    /// Home Assistant's button card (hui-button-card): a flex column centred in the card, 4 % of
    /// the width above and below, the icon 40 % of the width (or its icon_height) but at most 80 %
    /// of the card's height, 8 px, then the name and the state. As tall as that content; taller
    /// (a stack's row, a square grid cell, section rows): the content in the middle; shorter
    /// (fixed section rows): the icon gives up the room.
    #[derive(Default)]
    pub struct ButtonCard {
        pub icon: RefCell<Option<super::ScaledIcon>>,
        pub labels: RefCell<Vec<gtk::Widget>>,
        /// The card may be shorter than its content (fixed section rows): the icon shrinks.
        pub shrink: Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for ButtonCard {
        const NAME: &'static str = "HcButtonCard";
        type Type = super::ButtonCard;
        type ParentType = gtk::Widget;

        fn class_init(klass: &mut Self::Class) {
            klass.set_css_name("box");
        }
    }

    impl ObjectImpl for ButtonCard {
        fn constructed(&self) {
            self.parent_constructed();
            self.obj().set_overflow(gtk::Overflow::Hidden);
        }
        fn dispose(&self) {
            while let Some(c) = self.obj().first_child() {
                c.unparent();
            }
        }
    }

    pub struct Plan {
        pub pad: i32,
        pub icon: i32,
        pub gap: i32,
        pub labels: Vec<i32>,
    }

    impl Plan {
        pub fn rest(&self) -> i32 {
            2 * self.pad + self.gap + self.labels.iter().sum::<i32>()
        }
        pub fn total(&self) -> i32 {
            self.rest() + self.icon
        }
    }

    impl ButtonCard {
        /// The content's sizes at `width` (its natural icon).
        pub fn plan(&self, width: i32) -> Plan {
            let icon = self.icon.borrow().clone().filter(|i| i.is_visible());
            let labels: Vec<gtk::Widget> = self.labels.borrow().iter().filter(|l| l.should_layout()).cloned().collect();
            let icon_h = icon.as_ref().map(|i| {
                let f = i.imp().fixed.get();
                if f > 0 { f } else { (width as f64 * i.imp().share.get()).round() as i32 }
            });
            Plan {
                pad: (width as f64 * 0.04).round() as i32,
                icon: icon_h.unwrap_or(0),
                gap: if icon_h.is_some() && !labels.is_empty() { 8 } else { 0 },
                labels: labels.iter().map(|l| { let m = l.measure(gtk::Orientation::Vertical, width); m.1.max(m.0) }).collect(),
            }
        }
    }

    impl WidgetImpl for ButtonCard {
        fn request_mode(&self) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }

        fn measure(&self, o: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            if o == gtk::Orientation::Horizontal {
                // As narrow as its labels allow; the icon follows the width.
                let mut min = 0;
                for l in self.labels.borrow().iter().filter(|l| l.should_layout()) {
                    min = min.max(l.measure(o, -1).0);
                }
                return (min, min.max(96), -1, -1);
            }
            // Without a width: the height at the smallest width (GTK's height-for-width contract).
            let w = if for_size < 0 { self.measure(gtk::Orientation::Horizontal, -1).0 } else { for_size };
            let p = self.plan(w);
            (if self.shrink.get() { p.rest() } else { p.total() }, p.total(), -1, -1)
        }

        fn size_allocate(&self, width: i32, height: i32, _baseline: i32) {
            let p = self.plan(width);
            // Too little room: the icon shrinks by its share of the overflow, as a flex item does
            // (the texts keep their lines), never taller than 80 % of the card (its max-height).
            let lines: i32 = p.labels.iter().sum();
            let over = (p.total() - height).max(0);
            let icon = if p.icon > 0 { p.icon - over * p.icon / (p.icon + lines).max(1) } else { 0 };
            let icon = icon.min(height * 4 / 5).max(0);
            // The content in the middle (overflowing on both sides when it doesn't fit).
            let used = p.rest() + icon;
            let mut y = (height - used) / 2 + p.pad;
            let at = |w: &gtk::Widget, y: i32, h: i32| w.allocate(width, h, -1, Some(gtk::gsk::Transform::new().translate(&gtk::graphene::Point::new(0.0, y as f32))));
            if let Some(i) = self.icon.borrow().as_ref().filter(|i| i.is_visible()) {
                at(i.upcast_ref(), y, icon);
                y += icon + p.gap;
            }
            for (l, h) in self.labels.borrow().iter().filter(|l| l.should_layout()).zip(&p.labels) {
                at(l, y, *h);
                y += h;
            }
        }

        fn compute_expand(&self, h: &mut bool, v: &mut bool) {
            *h = false;
            *v = false;
        }
    }
}

glib::wrapper! {
    pub struct Fit(ObjectSubclass<imp::Fit>) @extends gtk::Widget, @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Fit {
    /// Holds `child`; `fixed` > 0 sets its height, `square` makes it as tall as it's wide.
    pub fn new(child: &impl IsA<gtk::Widget>, fixed: i32, square: bool) -> Self {
        let f: Self = glib::Object::new();
        f.imp().fixed.set(fixed);
        f.imp().ratio.set(if square { 1.0 } else { 0.0 });
        child.set_parent(&f);
        f
    }
}

impl Fit {
    /// Holds `child` at a height of `ratio` times its width (a picture's shape).
    pub fn aspect(child: &impl IsA<gtk::Widget>, ratio: f64) -> Self {
        let f = Self::new(child, 0, false);
        f.imp().ratio.set(ratio);
        f
    }

    /// A new shape (the picture it holds turned out to be another).
    pub fn set_ratio(&self, ratio: f64) {
        if (self.imp().ratio.get() - ratio).abs() > 1e-4 {
            self.imp().ratio.set(ratio);
            self.queue_resize();
        }
    }
}

glib::wrapper! {
    pub struct SectionGrid(ObjectSubclass<imp::SectionGrid>) @extends gtk::Widget, @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl SectionGrid {
    /// Home Assistant's section grid: 12 columns `col_gap` apart, rows `row_gap` apart.
    pub fn new(col_gap: i32, row_gap: i32) -> Self {
        let g: Self = glib::Object::new();
        g.imp().col_gap.set(col_gap);
        g.imp().row_gap.set(row_gap);
        g
    }

    /// Puts a card at (col, row), `cols` wide and `rows` tall; `fixed` px tall or its own height.
    pub fn attach(&self, w: &impl IsA<gtk::Widget>, col: i32, row: i32, cols: i32, rows: i32, fixed: Option<i32>) {
        w.set_parent(self);
        self.imp().items.borrow_mut().push(imp::Item { w: w.clone().upcast(), col, row, cols: cols.clamp(1, 12), rows: rows.max(1), fixed });
        self.queue_resize();
    }
}

glib::wrapper! {
    pub struct ScaledIcon(ObjectSubclass<imp::ScaledIcon>) @extends gtk::Widget, @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl ScaledIcon {
    /// An icon `share` of its width wide (and never taller than it's allowed), or `fixed` px.
    pub fn new(share: f64, fixed: i32) -> Self {
        let i: Self = glib::Object::new();
        i.imp().share.set(share);
        i.imp().fixed.set(fixed);
        i
    }

    pub fn set_icon_name(&self, name: Option<&str>) {
        let new = name.map(str::to_owned);
        if *self.imp().name.borrow() != new {
            self.imp().name.replace(new);
            self.queue_draw();
        }
    }
}

glib::wrapper! {
    pub struct ButtonCard(ObjectSubclass<imp::ButtonCard>) @extends gtk::Widget, @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl ButtonCard {
    /// Lays out `icon` and `labels` (name, state) like Home Assistant's button card; `shrink`: it
    /// may be given less height than its content (fixed section rows).
    pub fn new(icon: &ScaledIcon, labels: &[&gtk::Widget], shrink: bool) -> Self {
        let b: Self = glib::Object::new();
        icon.set_parent(&b);
        b.imp().icon.replace(Some(icon.clone()));
        for l in labels {
            l.set_parent(&b);
        }
        b.imp().labels.replace(labels.iter().map(|l| (*l).clone()).collect());
        b.imp().shrink.set(shrink);
        b
    }
}

/// Wraps a card so it can never push the page wider than the window.
pub fn fit(w: &impl IsA<gtk::Widget>) -> gtk::Widget {
    Fit::new(w, 0, false).upcast()
}
