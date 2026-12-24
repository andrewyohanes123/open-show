//! A searchable list of the installed fonts.

use super::scale::sized;
use gpui_kit::{
    component::select::{SearchableVec, Select, SelectEvent, SelectState},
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
    div().w(sized(180.0)).flex_none().child(Select::new(state).placeholder("Font"))
}
