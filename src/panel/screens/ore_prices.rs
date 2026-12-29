//! What ore is counted at (`crate::mining::price`): compressed or raw, and how
//! much of that the buyer pays. For a session in the Mining window, and for
//! new ones in the settings.

use std::rc::Rc;

use gpui::{
    div, prelude::*, App, Context, Entity, Focusable as _, IntoElement, Subscription, Window,
};

use super::display::parse_number;
use crate::mining::price::{Priced, Terms, PAYS};
use crate::panel::crew::Crew;
use crate::panel::kit::{
    row, set_text, FormRow, HelpIcon, InputEvent, InputState, Note, Radios, StepAction, TextInput,
    Tone,
};
use crate::panel::theme::{color, size, text, tokens};

/// After where they're from.
const NOT_PAID: &str = "They aren't what a buyer pays.";
const PRICES_HELP: &str = "Compressed: what the ore brings once it's compressed, one unit for \
     one, as raw ore is hardly traded. Raw: for a buyer who takes it as it's mined.";
const PAYS_HELP: &str = "How much of the average price the buyer pays, from 1 to 200%.";
/// The same in the Mining window, where there's less room.
const IN_LINE_PRICES: &str = "Compressed: sold compressed\nRaw: sold as mined";
const IN_LINE_PAYS: &str = "Share of EVE's average";

type Get = Rc<dyn Fn(&App) -> Terms>;
type Set = Rc<dyn Fn(Terms, &mut App)>;

pub struct OrePrices {
    get: Get,
    set: Set,
    crew: Entity<Crew>,
    pays: Entity<InputState>,
    /// What Dopamisk wrote in it: anything else was typed.
    filled: String,
    /// Side by side, not in a form's rows.
    in_line: bool,
    _subs: [Subscription; 2],
}

impl OrePrices {
    pub fn new(
        get: impl Fn(&App) -> Terms + 'static,
        set: impl Fn(Terms, &mut App) + 'static,
        in_line: bool,
        crew: &Entity<Crew>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let pays = cx.new(|cx| InputState::new(window, cx));
        let typed = cx.subscribe_in(&pays, window, |this, _, ev: &InputEvent, window, cx| {
            if let InputEvent::Blur | InputEvent::PressEnter { .. } = ev {
                this.take(cx);
                // What's kept, or as it was.
                this.fill(window, cx);
            }
        });
        // What was typed counts as well if another session's tab is pressed.
        cx.on_release(|form: &mut Self, cx| form.take(cx)).detach();
        let mut form = OrePrices {
            get: Rc::new(get),
            set: Rc::new(set),
            crew: crew.clone(),
            pays,
            filled: String::new(),
            in_line,
            // Newer ones may have come.
            _subs: [typed, cx.observe(crew, |_, _, cx| cx.notify())],
        };
        form.fill(window, cx);
        form
    }

    fn fill(&mut self, window: &mut Window, cx: &mut App) {
        self.filled = (self.get)(cx).pays().to_string();
        set_text(&self.pays, &self.filled, window, cx);
    }

    /// What was typed, if it's a number.
    fn take(&mut self, cx: &mut App) {
        let says = self.pays.read(cx).value();
        if let Some(typed) = parse_number(&says).filter(|_| says != self.filled) {
            self.pay(typed, cx);
        }
    }

    /// They may have been changed elsewhere.
    pub fn show(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.pays.read(cx).focus_handle(cx).is_focused(window) {
            // The field may only tell later that it was left.
            self.take(cx);
            self.fill(window, cx);
        }
        cx.notify();
    }

    fn change(&self, terms: Terms, cx: &mut App) {
        if terms != (self.get)(cx) {
            (self.set)(terms, cx);
        }
    }

    fn pay(&self, percent: u32, cx: &mut App) {
        let buyer_pays = percent.clamp(*PAYS.start(), *PAYS.end());
        let terms = (self.get)(cx);
        self.change(
            Terms {
                buyer_pays,
                ..terms
            },
            cx,
        );
    }
}

impl Render for OrePrices {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(window, cx);
        let terms = (self.get)(cx);
        let this = cx.entity();
        let prices = Radios::new("ore-prices", Priced::ALL.map(Priced::label))
            .selected(Priced::ALL.iter().position(|p| *p == terms.prices))
            .on_select(move |i, _, cx| {
                this.update(cx, |form, cx| {
                    let prices = Priced::ALL[i];
                    let terms = (form.get)(cx);
                    form.change(Terms { prices, ..terms }, cx);
                })
            });
        let this = cx.entity();
        let pays = TextInput::new(&self.pays)
            .accessibility_label("Buyer Pays, in percent")
            .number(move |action, window, cx| {
                this.update(cx, |form, cx| {
                    let now = (form.get)(cx).pays();
                    let next = match action {
                        StepAction::Increment => now + 1,
                        StepAction::Decrement => now - 1,
                    };
                    form.pay(next, cx);
                    form.fill(window, cx);
                })
            });
        let pays = div().flex_none().w(size::NUMBER_FIELD).child(pays);
        let word = |says: &'static str| {
            div()
                .flex_none()
                .text_size(text::DETAIL)
                .text_color(color(t.text_secondary))
                .child(says)
        };
        if self.in_line {
            // The link that opens it has where they're from.
            let prices_help = HelpIcon::new("ore-prices-help", IN_LINE_PRICES);
            let pays_help = HelpIcon::new("buyer-pays-help", IN_LINE_PAYS);
            let pair = || div().flex().flex_none().items_center().gap(size::S8);
            return row()
                .gap_x(size::S24)
                .child(
                    pair()
                        .child(word("Prices"))
                        .child(prices)
                        .child(prices_help),
                )
                .child(
                    pair()
                        .child(word("Buyer Pays"))
                        .child(pays)
                        .child(word("%"))
                        .child(pays_help),
                );
        }
        let from = self.crew.read(cx).prices_from();
        let help = format!("{from} {NOT_PAID} {PRICES_HELP}");
        let prices_help = HelpIcon::new("ore-prices-help", help);
        let pays_help = HelpIcon::new("buyer-pays-help", PAYS_HELP);
        div()
            .flex()
            .flex_col()
            .child(FormRow::new("Prices").child(prices).child(prices_help))
            .child(Note::new(from, Tone::Secondary).dense())
            .child(
                FormRow::new("Buyer Pays")
                    .child(pays)
                    .child(word("%"))
                    .child(pays_help),
            )
    }
}
