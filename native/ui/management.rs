//! U05–U07 and U18 share one navigation rail. A section change retires
//! editor focus and simulation state before opening another document.
use super::{
    archive::{self, Section},
    *,
};

pub(super) fn shows_rail(w: f32, h: f32) -> bool {
    w >= 1100. && h >= 540.
}

impl Panel {
    pub(super) fn management(&mut self, ui: &mut Ui<'_>, s: &mut State, w: f32, ime: bool) {
        let pair = self.pair_heading(s);
        let (section, title, subtitle) = if self.managing_templates(s) {
            (
                Section::Templates,
                "常用模板",
                if self.template_tag() == 41 {
                    "模板编辑   /   草稿"
                } else {
                    "模板管理"
                },
            )
        } else {
            let section = if self.workflows {
                Section::Workflows
            } else {
                Section::Rules
            };
            let title = if self.workflows {
                "工作流"
            } else {
                "自动规则"
            };
            match self.rules_tag() {
                132 => (section, title, "此设备的配置"),
                133 => (section, title, "已发布版本"),
                135 => (section, title, "保存中"),
                141 => (section, "冲突示例", "只读"),
                142 => (section, "本次命中", "只读   /   资料库"),
                140 | 143 => (
                    section,
                    if self.workflows {
                        "工作流详情"
                    } else {
                        "规则详情"
                    },
                    "只读   /   资料库",
                ),
                144..=230 => (section, title, "编辑草稿"),
                134 => (section, title, "确认变更"),
                _ => match pair.as_deref() {
                    Some(label) => (section, "顺序联测", label),
                    None => (section, "模拟运行", "规则联测"),
                },
            }
        };
        ui.row()
            .w_fill()
            .h(63)
            .items_center()
            .gap(12)
            .px(22)
            .children(|ui| {
                ui.image(logo()).size(29, 29);
                ui.text(title).text_size(19).font_bold();
                ui.row().w_fill().h_fill().drag_window();
                ui.text(subtitle)
                    .text_size(14)
                    .font_medium()
                    .text_color(MUTED);
            });
        line(ui);
        ui.row().fill().children(|ui| {
            if let Some(dest) = archive::navigation(ui, s, section.clone())
                && dest != section
            {
                self.switch_section(ui, s, dest);
                return;
            }
            ui.column()
                .fill()
                .px(28)
                .py(22)
                .overflow_hidden()
                .children(|ui| {
                    let inner = w - archive::NAV_WIDTH - 58.;
                    if self.managing_rules(s) {
                        ui.key(("rules", self.rules_tag()), |ui| {
                            self.draw_rules(ui, s, inner, ime)
                        });
                    } else if self.managing_templates(s) {
                        ui.key(("templates", self.template_tag()), |ui| {
                            self.draw_templates(ui, s, inner, ime)
                        });
                    }
                });
        });
    }

    fn switch_section(&mut self, ui: &mut Ui<'_>, s: &mut State, dest: Section) {
        if s.busy() || s.is_saving() {
            return;
        }
        s.discard_simulation();
        self.rules = None;
        self.templates = None;
        self.workflows = false;
        self.editing = false;
        self.field = None;
        match dest {
            Section::History | Section::Favorites => {
                s.open(Invocation::default());
                if dest == Section::Favorites {
                    s.set_favorites_only(true);
                }
                s.open_archive();
            }
            Section::Templates => {
                s.show_settings();
                self.open_templates(ui, s);
            }
            Section::Rules => {
                s.show_settings();
                self.open_rules(ui, s, None);
            }
            Section::Workflows => self.open_workflows(ui, s),
            Section::Privacy => self.open_preferences(ui, s, 1),
            Section::Settings => self.open_preferences(ui, s, 0),
            Section::Group(_) | Section::Groups | Section::Clear => return,
        }
        ui.clear_focus();
        ui.request_repaint();
        s.wake();
    }
}
