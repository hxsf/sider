//! Display only declarations already accepted by the template parser.
use super::*;

pub(super) fn inline_fits(body: &str, w: f32) -> bool {
    if body.contains(['\r', '\n', '\t']) || !body.contains("{{") {
        return false;
    }
    let mut width = 44.;
    let mut rest = body;
    while let Some((text, after)) = rest.split_once("{{") {
        let Some((decl, end)) = after.split_once("}}") else {
            return false;
        };
        let name = decl.split(['?', '=', '|']).next().unwrap_or_default();
        width +=
            text.chars().count() as f32 * 22. + (name.chars().count().max(5) as f32) * 17. + 68.;
        rest = end;
    }
    width + rest.chars().count() as f32 * 22. < w
}

pub(super) fn sample_result(p: &Pattern, date: &str, body: &str) -> Result<String, &'static str> {
    let values = p
        .fields()
        .iter()
        .map(|field| {
            if !field.required {
                None
            } else if body.contains(&format!("{{{{{}|url}}}}", field.name)) {
                Some(SAMPLE.to_owned())
            } else {
                Some("试填示例".to_owned())
            }
        })
        .collect::<Vec<_>>();
    p.render(SAMPLE, date, &values)
}

#[derive(Clone, Copy, PartialEq)]
enum Source {
    Required,
    Optional,
    Previous,
    Url,
    Markdown,
    Date,
    Default,
}

pub(super) struct Variable<'a> {
    name: &'a str,
    pub(super) raw: &'a str,
    sample: &'a str,
    kind: &'static str,
    source: Source,
}

pub(super) fn variables<'a>(body: &'a str, p: &'a Pattern, date: &'a str) -> Vec<Variable<'a>> {
    use Source::*;
    let mut rows = Vec::new();
    for (index, _) in body.match_indices("{{") {
        let Some((decl, _)) = body[index + 2..].split_once("}}") else {
            continue;
        };
        let name = decl.split(['?', '=', '|']).next().unwrap_or_default();
        if rows.iter().any(|r: &Variable<'_>| r.name == name) {
            continue;
        }
        let (kind, source, sample) = match name {
            "内容" => (
                "必需输入",
                if decl.ends_with("|url") {
                    Url
                } else if decl.ends_with("|md") {
                    Markdown
                } else {
                    Previous
                },
                "example.com/guide…",
            ),
            "日期" => ("自动", Date, date),
            _ => {
                let Some(f) = p.fields().iter().find(|f| f.name == name) else {
                    continue;
                };
                if let Some(default) = &f.default {
                    ("选填", Default, default.as_str())
                } else if f.required {
                    (
                        "必填",
                        Required,
                        if decl.ends_with("|url") {
                            SAMPLE
                        } else {
                            "试填示例"
                        },
                    )
                } else {
                    ("选填", Optional, "留空")
                }
            }
        };
        rows.push(Variable {
            name,
            raw: &body[index..index + 4 + decl.len()],
            sample,
            kind,
            source,
        });
    }
    rows
}

impl Variable<'_> {
    pub(super) fn draw(
        &self,
        ui: &mut Ui<'_>,
        widths: [f32; 3],
        compact: bool,
        busy: bool,
    ) -> Option<String> {
        use Source::*;
        let mut out = None;
        ui.row()
            .w_fill()
            .items_center()
            .h(if compact { 46 } else { 53 })
            .children(|ui| {
                ui.text(if self.name == "内容" {
                    "上一步内容"
                } else {
                    self.name
                })
                .font_medium()
                .w(widths[0])
                .truncate()
                .text_size(16);
                ui.row().w(widths[1]).items_center().children(|ui| {
                    let options: &[(Source, &str)] = match self.source {
                        Required | Optional => &[(Required, "运行时填写"), (Optional, "允许留空")],
                        Previous | Url | Markdown => &[
                            (Previous, "上一步内容"),
                            (Url, "上一步的网址"),
                            (Markdown, "Markdown 转义"),
                        ],
                        Date | Default => {
                            ui.text(if self.source == Date {
                                "本次日期"
                            } else {
                                "使用默认值"
                            })
                            .font_medium();
                            return;
                        }
                    };
                    let mut selected = self.source;
                    if ui
                        .select(&mut selected, options)
                        .w((widths[1] - 36.).floor())
                        .aria_label(format!("取值方式 · {}", self.name))
                        .disabled(busy)
                        .changed()
                    {
                        let format = self.raw.split_once('|').map_or("", |(_, r)| {
                            if r.starts_with("url") { "|url" } else { "|md" }
                        });
                        let next = match selected {
                            Required | Optional => format!(
                                "{{{{{}{}{format}}}}}",
                                self.name,
                                if selected == Optional { "?" } else { "" }
                            ),
                            Previous => "{{内容}}".into(),
                            Url => "{{内容|url}}".into(),
                            Markdown => "{{内容|md}}".into(),
                            Date | Default => return,
                        };
                        out = Some(next);
                    }
                });
                ui.text(self.kind).font_medium().w(widths[2]);
                ui.text(self.sample).truncate().w_fill().text_color(MUTED);
            });
        out
    }
}
