//! A searchable list of the installed fonts, and a menu of their weights.

use super::widgets::*;
use crate::fonts::{nearest, weight_name, weights_of};
use gpui_kit::{
    component::{
        Side,
        button::Button,
        menu::{DropdownMenu, PopupMenuItem},
        select::{SearchableVec, Select, SelectEvent, SelectState},
    },
    prelude::*,
    *,
};

pub type Fonts = SelectState<SearchableVec<SharedString>>;
pub type FontEvent = SelectEvent<SearchableVec<SharedString>>;

pub fn fonts<T: 'static>(
    current: &str,
    window: &mut Window,
    cx: &mut Context<T>,
) -> Entity<Fonts> {
    let names: Vec<SharedString> =
        cx.text_system().all_font_names().into_iter().map(Into::into).collect();
    let current = SharedString::from(current.to_owned());
    cx.new(|cx| {
        let mut state =
            SelectState::new(SearchableVec::new(names), None, window, cx).searchable(true);
        state.set_selected_value(&current, window, cx);
        state
    })
}

pub fn font_picker(state: &Entity<Fonts>) -> impl IntoElement {
    // It gives way where there is little room, as in the theme editor.
    div().w(sized(180.0)).min_w(sized(90.0)).child(Select::new(state).placeholder("Font"))
}

/// The weights of a font, from thin to black. A font without the current one
/// is drawn in the nearest, so that is the one marked.
pub fn weight_picker<Choose, Closed>(
    family: &SharedString,
    current: u16,
    choose: Choose,
    closed: Closed,
) -> impl IntoElement + use<Choose, Closed>
where
    Choose: Fn(u16, &mut Window, &mut App) + Clone + 'static,
    Closed: Fn(&mut Window, &mut App) + 'static,
{
    let weights = weights_of(family);
    let current = nearest(&weights, current);
    Button::new("weight")
        .outline()
        .flex_none()
        .label(weight_name(current))
        .dropdown_caret(true)
        .tooltip("Weight of the letters")
        .dropdown_menu(move |menu, _, _| {
            weights.iter().fold(menu.check_side(Side::Right), |menu, weight| {
                let (weight, choose) = (*weight, choose.clone());
                menu.item(
                    PopupMenuItem::new(weight_name(weight))
                        .checked(weight == current)
                        .on_click(move |_, window, cx| choose(weight, window, cx)),
                )
            })
        })
        .on_open_change(move |open, window, cx| {
            if !*open {
                closed(window, cx);
            }
        })
}
