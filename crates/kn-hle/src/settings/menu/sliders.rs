//! Engine graphics only. Keep "follow the title" outside the scale: it is
//! not a step below Low, and a title-only Custom/Special is not Ultra.
use super::*;
use kn_gpu::overlay::{Scale, Slider};

pub(super) const TRACK: u16 = 28;
pub(super) const READOUT: u16 = TRACK + Slider::COLUMNS + 1;
const SOURCE: u16 = 53;

fn id(item: Item) -> u16 {
    let index = match item {
        Item::EngineTool(t) => t as usize,
        Item::Opt(o) => ENGINE_TOOLS.len() + o,
        _ => unreachable!("only engine graphics have sliders"),
    };
    u16::try_from(index).expect("engine menu item id")
}

// The All filter is selectable. Default and Custom/Current are not extra
// quality levels. Only expose explicit settings and the four real presets.
fn first(item: Item) -> usize {
    usize::from(item != Item::EngineTool(EngineTool::CategoryFilter))
}

fn readout(opt: &super::super::Opt, choice: Pick) -> (Option<usize>, String) {
    let choices = opt.def.choices;
    let value = if let Some((_, number)) = opt.env.as_ref() {
        opt.number(*number)
    } else if let Some(c) = choice.and_then(|i| choices.get(i)) {
        c.text.to_owned()
    } else if let Some(v) = opt.title {
        opt.number(v)
    } else if let Some(text) = opt.def.series_x {
        text.to_owned()
    } else {
        return (None, "—".to_owned());
    };
    let at = choices.iter().position(|c| c.text.eq_ignore_ascii_case(&value));
    (at, super::super::display_choice(opt.def.target, &value))
}

/// Left/right in edit mode moves the visible thumb, not the file index.
/// Up/down retains the complete list, including an explicit return to the
/// title. A horizontal round trip from an inherited stop stays inherited.
pub(super) fn nudge(s: &State, item: Item, edit: usize, right: bool) -> usize {
    let start = first(item);
    let Some(last) = item_choice_count(s, item).checked_sub(start + 1) else {
        return edit;
    };
    let inherited = match item {
        Item::Opt(i) if edit == 0 || s.opts[i].wanted.is_none() => readout(&s.opts[i], None).0,
        _ => None,
    };
    let next = match edit.checked_sub(start).or(inherited) {
        Some(stop) if right => (stop + 1).min(last),
        Some(stop) => stop.saturating_sub(1),
        None if right => 0,
        None => last,
    };
    if inherited == Some(next) { 0 } else { next + start }
}

pub(super) fn engine_row(s: &State, item: Item, selected: bool) -> Row {
    let drag = s.menu.drag.filter(|d| selected && d.item == item);
    let edit = drag.map(|d| d.preview).or(s.menu.edit.filter(|_| selected));
    let mut bar = Slider {
        id: id(item),
        scale: Scale::Tabs,
        steps: u8::try_from(item_choice_count(s, item) - first(item)).expect("engine stop count"),
        at: None,
        editing: edit.is_some(),
        locked: false,
    };
    let mut source = None;
    let (label, value, badge) = match item {
        Item::Opt(i) => {
            let opt = &s.opts[i];
            let choice = edit.map_or(opt.wanted, pick);
            let (at, text) = readout(opt, choice);
            bar.at = at.map(|i| i as u8);
            bar.scale = match opt.def.choices {
                [lo, _, _, hi] if lo.text == "low" && hi.text == "ultra" => Scale::Grades,
                _ => Scale::Range,
            };
            bar.locked = opt.env.is_some();
            let badge = if bar.locked {
                (kn_core::i18n::text("menu.when.env"), Tone::BadgeFixed)
            } else {
                let reset = choice.is_some();
                // Some title-only names (e.g. German Custom) need the
                // whole readout; do not clip them just for a source tag.
                if reset || kn_core::i18n::display_width(&text) <= 8 {
                    let key = if reset { "menu.slider.reset" } else { "menu.value.title" };
                    source = Some(span(SOURCE, kn_core::i18n::text(key), Tone::Original { reset }));
                }
                when_badge(opt.when(s.live))
            };
            (setting_label(opt.def), text, badge)
        }
        Item::EngineTool(tool) => {
            let at = edit.unwrap_or_else(|| tool.current_index(s));
            bar.at = at.checked_sub(first(item)).map(|i| i as u8);
            (tool.label(), tool.display_choice_at(s, at), when_badge(When::Now))
        }
        _ => unreachable!("only engine graphics have sliders"),
    };
    let value_tone = if bar.locked {
        Tone::Fixed
    } else if bar.editing {
        Tone::ValueEdit
    } else {
        Tone::Value
    };
    let mut spans = vec![
        span(LABEL_AT, label, if selected { Tone::Heading } else { Tone::Text }),
        span(TRACK, "", Tone::Slider(bar)),
        span(READOUT, value, value_tone),
    ];
    spans.extend(source);
    spans.push(span(WHEN_AT, badge.0, badge.1));
    row(if selected { Band::Selected } else { Band::Plain }, spans)
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Drag {
    item: Item,
    slider: Slider,
    // Normalised client coordinates at press time. The track stays captured
    // even if the pointer crosses another row or a freshly rasterised menu.
    left: f32,
    right: f32,
    preview: usize,
}

impl Drag {
    fn sample(&self, nx: f32) -> Option<usize> {
        self.slider
            .stop((nx - self.left) / (self.right - self.left))
            .map(|step| first(self.item) + step)
    }
}

/// Some means the pointer belongs to a slider row control. Never drop a click
/// on an old hit map through to a different setting after scrolling/filtering.
pub(super) fn press(s: &mut State, layout: &MiddleLayout, row: usize, item: Item, u: f32) -> Option<bool> {
    let engine = s.menu.page == MenuTab::Untested as usize;
    let Some(track) = layout
        .grid
        .spans
        .get(row)?
        .iter()
        .find(|h| matches!(h.tone, Tone::Slider(_)))
    else {
        return engine.then_some(false);
    };
    if !engine {
        return Some(false);
    }
    let Tone::Slider(slider) = track.tone else { return None };
    if slider.id != id(item) || usize::from(slider.steps) + first(item) != item_choice_count(s, item) {
        return Some(false);
    }
    let (_, hit) = layout.grid.span_at(row, u)?;
    match hit.tone {
        Tone::Slider(_) => {}
        Tone::Original { reset } => {
            if reset
                && let Item::Opt(i) = item
                && s.opts[i].env.is_none()
            {
                focus(s, row);
                apply_item_index(s, item, 0);
                return Some(true);
            }
            return Some(false);
        }
        _ => return None,
    }
    let locked = matches!(item, Item::Opt(i) if s.opts[i].env.is_some());
    if slider.locked || locked {
        return Some(false);
    }
    let [x0, _, x1, _] = layout.rect;
    let left = x0 + hit.u0 * (x1 - x0);
    let right = x0 + hit.u1 * (x1 - x0);
    if right <= left || hit.u1 <= hit.u0 {
        return Some(false);
    }
    let Some(step) = slider.stop((u - hit.u0) / (hit.u1 - hit.u0)) else {
        return Some(false);
    };
    focus(s, row);
    s.menu.drag = Some(Drag {
        item,
        slider,
        left,
        right,
        preview: step + first(item),
    });
    Some(true)
}

fn focus(s: &mut State, row: usize) {
    let page = s.menu.page;
    s.menu.cursor[page] = s.menu.top[page] + row - FIRST_ITEM_ROW;
    s.menu.edit = None;
    s.menu.note = None;
}

/// Preview only when crossing a stop. No writes, live queueing, filter
/// changes or preset application on mouse-down or while scrubbing.
pub(super) fn motion(menu: &mut Menu, nx: f32, held: bool) -> bool {
    let Some(drag) = menu.drag.as_mut() else { return false };
    if !held {
        menu.drag = None;
        return true;
    }
    if let Some(next) = drag.sample(nx)
        && next != drag.preview
    {
        drag.preview = next;
        return true;
    }
    false
}

pub(super) fn release(s: &mut State, nx: f32) -> bool {
    let Some(drag) = s.menu.drag.take() else { return false };
    let page = s.menu.page;
    if s.menu.open
        && page == MenuTab::Untested as usize
        && items_on_page(s, page).get(s.menu.cursor[page]) == Some(&drag.item)
        && !matches!(drag.item, Item::Opt(i) if s.opts[i].env.is_some())
        && let Some(next) = drag.sample(nx)
        && next < item_choice_count(s, drag.item)
        && next != item_current_index(s, drag.item)
    {
        apply_item_index(s, drag.item, next);
    }
    true
}
