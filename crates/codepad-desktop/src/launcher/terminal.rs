use super::{
    editor::{field, input, value},
    *,
};
use codepad_core::TerminalPreference;
use gpui_kit::App;

const SYSTEM: &str = "system";
const CUSTOM: &str = "custom";
const TEMPLATE: &str = "-e {shell} {args}";

struct Choice {
    kind: &'static str,
    title: &'static str,
    icon: Glyph,
}

const fn choice(kind: &'static str, title: &'static str, icon: Glyph) -> Choice {
    Choice { kind, title, icon }
}

const CUSTOM_CHOICE: Choice = choice(CUSTOM, "Custom", Glyph::Wrench);

#[cfg(windows)]
const CHOICES: &[Choice] = &[
    choice(SYSTEM, "System default", Glyph::AppWindow),
    choice("windows-terminal", "Windows Terminal", Glyph::AppWindow),
    choice("powershell", "Windows PowerShell", Glyph::SquareTerminal),
    choice("pwsh", "PowerShell 7", Glyph::SquareTerminal),
    CUSTOM_CHOICE,
];
#[cfg(target_os = "macos")]
const CHOICES: &[Choice] = &[choice(SYSTEM, "Terminal", Glyph::AppWindow), CUSTOM_CHOICE];
#[cfg(not(any(windows, target_os = "macos")))]
const CHOICES: &[Choice] = &[
    choice(SYSTEM, "Automatic", Glyph::AppWindow),
    choice("gnome-terminal", "GNOME Terminal", Glyph::SquareTerminal),
    choice("konsole", "Konsole", Glyph::SquareTerminal),
    choice("xterm", "Xterm", Glyph::SquareTerminal),
    CUSTOM_CHOICE,
];

pub(super) fn host_name(kind: &str) -> &str {
    let kind = if kind.is_empty() { SYSTEM } else { kind };
    CHOICES
        .iter()
        .find(|choice| choice.kind == kind)
        .map_or(kind, |choice| choice.title)
}

pub(super) struct Terminal {
    kind: Option<String>,
    pub(super) command: Entity<InputState>,
    pub(super) arguments: Entity<InputState>,
}

impl Terminal {
    pub(super) fn new(
        value: Option<TerminalPreference>,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        let command = value.as_ref().map_or("", |preference| &preference.command);
        let arguments = value
            .as_ref()
            .map_or(TEMPLATE, |preference| &preference.args);
        Self {
            command: input(command, "Full executable path", window, cx),
            arguments: input(arguments, TEMPLATE, window, cx),
            kind: value.map(|preference| {
                if preference.kind.is_empty() {
                    SYSTEM.to_owned()
                } else {
                    preference.kind
                }
            }),
        }
    }

    pub(super) fn is_custom(&self) -> bool {
        self.kind.as_deref() == Some(CUSTOM)
    }

    pub(super) fn matches(&self, original: Option<&TerminalPreference>, cx: &App) -> bool {
        let normalized = original.map(|pref| TerminalPreference {
            kind: if pref.kind.is_empty() {
                SYSTEM.to_owned()
            } else {
                pref.kind.clone()
            },
            command: pref.command.trim().to_owned(),
            args: pref.args.trim().to_owned(),
        });
        self.read(cx) == normalized
    }

    pub(super) fn read(&self, cx: &App) -> Option<TerminalPreference> {
        Some(TerminalPreference {
            kind: self.kind.clone()?,
            command: value(&self.command, cx).trim().to_owned(),
            args: value(&self.arguments, cx).trim().to_owned(),
        })
    }
}

impl Terminal {
    pub(super) fn select_kind(&mut self, kind: Option<&str>, window: &mut Window, cx: &mut App) {
        if kind == Some(CUSTOM)
            && self.kind.as_deref() != kind
            && value(&self.arguments, cx).is_empty()
        {
            self.arguments.update(cx, |state, cx| {
                state.set_value(TEMPLATE, window, cx);
            });
        }
        self.kind = kind.map(str::to_owned);
    }

    fn unavailable(&self) -> Option<Div> {
        self.kind
            .as_deref()
            .filter(|kind| !CHOICES.iter().any(|choice| choice.kind == *kind))
            .map(|kind| {
                row()
                    .gap_2()
                    .text_size(px(13.))
                    .text_color(rgb(AMBER))
                    .child(glyph(Glyph::CircleAlert, 14., AMBER))
                    .child(format!("{kind} isn't available on this system."))
            })
    }

    fn custom_fields(&self, global: bool, disabled: bool) -> Div {
        let (command_id, args_id) = if global {
            ("global-terminal-command", "global-terminal-args")
        } else {
            ("profile-terminal-command", "profile-terminal-args")
        };
        row()
            .gap_3()
            .child(field(
                "Terminal executable",
                command_id,
                &self.command,
                disabled,
            ))
            .child(field(
                "Terminal arguments",
                args_id,
                &self.arguments,
                disabled,
            ))
    }

    pub(super) fn render_fields<V: 'static>(
        &self,
        disabled: bool,
        on_select: impl Fn(&mut V, Option<&'static str>, &mut Window, &mut Context<V>) + Clone + 'static,
        cx: &mut Context<V>,
    ) -> Div {
        let mut choices = row().gap_2().flex_wrap();
        let options = [(None, "Default")].into_iter().chain(
            CHOICES
                .iter()
                .map(|choice| (Some(choice.kind), choice.title)),
        );
        for (kind, title) in options {
            let on_select = on_select.clone();
            choices = choices.child(
                Button::new(SharedString::from(format!(
                    "profile-terminal-{}",
                    kind.unwrap_or("inherit")
                )))
                .small()
                .label(title)
                .when(self.kind.as_deref() == kind, |button| button.primary())
                .disabled(disabled)
                .on_click(cx.listener(move |this, _, window, cx| {
                    on_select(this, kind, window, cx);
                })),
            );
        }
        column()
            .gap_2()
            .child(label("Terminal"))
            .children(self.unavailable())
            .child(choices)
            .when(self.is_custom(), |fields| {
                fields.child(self.custom_fields(false, disabled))
            })
    }
}

impl Launcher {
    pub(super) fn terminal_fields(&self, terminal: &Terminal, cx: &mut Context<Self>) -> Div {
        let disabled = self.busy.modal;
        let cards = div()
            .grid()
            .grid_cols(3)
            .gap_2()
            .children(CHOICES.iter().map(|choice| {
                let kind = choice.kind;
                let selected = terminal.kind.as_deref() == Some(kind);
                Button::new(SharedString::from(format!("global-terminal-{kind}")))
                    .h(px(42.))
                    .disabled(disabled)
                    .when(selected, |button| {
                        button.bg(rgb(SELECTED)).border_color(rgb(BLUE))
                    })
                    .child(
                        row()
                            .w_full()
                            .gap_3()
                            .child(glyph(choice.icon, 17., if selected { BLUE } else { MUTED }))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(13.5))
                                    .text_color(rgb(TEXT))
                                    .truncate()
                                    .child(choice.title),
                            )
                            .when(selected, |line| line.child(glyph(Glyph::Check, 15., BLUE))),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let Some(terminal) = this.terminal.as_mut() else {
                            return;
                        };
                        terminal.select_kind(Some(kind), window, cx);
                        if kind == CUSTOM {
                            cx.notify();
                        } else {
                            this.save_default_terminal(cx);
                        }
                    }))
            }));
        column()
            .gap_3()
            .children(terminal.unavailable())
            .child(cards)
            .when(terminal.is_custom(), |fields| {
                fields.child(
                    tile()
                        .p_4()
                        .gap_3()
                        .child(terminal.custom_fields(true, disabled))
                        .child(
                            row().justify_end().child(
                                Button::new("save-terminal")
                                    .small()
                                    .primary()
                                    .label("Save terminal")
                                    .icon(Glyph::Check)
                                    .disabled(disabled || self.terminal.is_none())
                                    .on_click(
                                        cx.listener(|this, _, _, cx| {
                                            this.save_default_terminal(cx)
                                        }),
                                    ),
                            ),
                        ),
                )
            })
    }
}
