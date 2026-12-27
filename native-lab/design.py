"""Small Kestrel-specific additions to the pinned Native UI, applied only in staging."""
from pathlib import Path

HERE=Path(__file__).resolve().parent


def adapt(result,lib,change,add):
    # The two renderers otherwise round 2160*.58 differently: 1256 vs 1248.
    # Match Kestrel's actual internal resolution for this lab preset.
    change("render/upscaler.rs","""    let steps = (f64::from(output) * f64::from(part) / f64::from(GRID) + 0.5).floor() as i32;
    steps.min(output / GRID).max(1) * GRID""","""    // Kestrel A/B: same pixels, not just the same preset name.
    let step = if (part - 0.58).abs() < 0.00001 && matches!(output,3840|2160) {16} else {GRID};
    let steps = (f64::from(output) * f64::from(part) / f64::from(step) + 0.5).floor() as i32;
    steps.min(output / step).max(1) * step""")
    add("render/upscaler.rs","""#[cfg(test)]
#[test]
fn kn_lab_identical_balanced_grid_and_other_sizes_untouched() {
    assert_eq!([3840,2160].map(|n| drawn(n,0.58)),[2224,1248]);
    assert_eq!([3840,2160].map(|n| drawn(n,1.0)),[3840,2160]);
    assert_eq!([2560,1440].map(|n| drawn(n,2.0/3.0)),[1704,960]);
}""")
    # Use the project's artwork and color system. Keep backend attribution on
    # the actual settings page, not just in the notices.
    look="panels/f1/look.rs"
    skin="panels/f1/overlay/dfont.rs"
    paint="panels/f1/overlay/dmenu.rs"
    menu="panels/f1/menu.rs"
    change(look,'title: "DARNER".to_owned(),','title: "KESTREL".to_owned(),')
    for old,new in [('(17, 13, 28)','(7, 15, 24)'),('(58, 43, 82)','(39, 69, 85)'),
                    ('(42, 32, 61)','(24, 45, 58)'),('(35, 26, 56)','(15, 32, 45)'),
                    ('(24, 18, 40)','(8, 22, 32)'),('(255, 79, 163)','(255, 157, 81)'),
                    ('(92, 235, 255)','(85, 229, 212)'),('(232, 226, 244)','(235, 246, 252)'),
                    ('(198, 190, 218)','(188, 211, 224)'),('(146, 136, 172)','(135, 164, 181)'),
                    ('(27, 21, 43)','(13, 32, 45)')]:
        change(skin,old,new)
    change(paint,'(71, 37, 101)','(16, 77, 82)')
    change(paint,'(53, 27, 77)','(21, 49, 66)')
    data=result[lib+paint].decode()
    wings=data[data.index('    // Draw the four tapered wings'):data.index('    c.text_mid(\n        px(84.0),')]
    change(paint,wings,"    // Lab branding is rasterized from the Kestrel sprite in paint_scaled.\n")
    change(paint,"    let mut px = c.rgba(theme::BG, 0xFF);","""    let mut px = c.rgba(theme::BG, 0xFF);
    kn_emblem(&mut px, c.width,c.height,layout(scale).0);""")
    change(paint,'    let note = cut(&mut c, &v.note, foot, px(w - 72.0) - link_w - px(24.0));',
           '''    let note = if v.note.trim().is_empty() {"NATIVE LAB   /   0.40.0-native.1     ·     Darner  2026.12.26.01"} else {&v.note};
    let note = cut(&mut c, note, foot, px(w - 72.0) - link_w - px(24.0));''')
    # Keep switches, notifications, quick cards, actions and the keyboard arrows.
    change(paint,"pub enum RowKind {\n",'''pub enum RowKind {
    KnLevel { option:usize, index:usize, count:usize },
''')
    change(paint,"struct Hits {\n",'''struct Hits {
    kn_tracks: Vec<(usize,usize,usize,[u32;4])>,
''')
    change(paint,"""            None if kind == RowKind::Action => {""","""            None if !dim && matches!(kind,RowKind::KnLevel { .. }) => {
                let RowKind::KnLevel {option,index,count}=kind else {unreachable!()};
                let end=right-50.0;
                let left=end-if g.dock {128.0} else {196.0};
                let y=top+34.0;
                let value_end=px(end);
                c.text_mid(px(right),mid,">",face,colour,true);
                c.text_mid(px(right-26.0),mid,"<",face,colour,true);
                back=Some((p(right-40.0) as u32,p(right-14.0) as u32));
                let text_face=font(15.0,picked);
                let text=cut(&mut c,value,text_face,px(end-left));
                c.text_mid(value_end,px(top+14.0),&text,text_face,colour,true);
                let x=left+(end-left)*index as f32/(count-1).max(1) as f32;
                c.round_rect((p(left),p(y-2.0),p(end),p(y+2.0)),p(2.0),theme::BORDER,theme::BORDER,1.0,None);
                if index>0 {
                    c.round_rect((p(left),p(y-2.0),p(x),p(y+2.0)),p(2.0),theme::CYAN,theme::MINT,1.0,None);
                }
                let ink=if picked {theme::WHITE} else {theme::CYAN};
                let r=if picked {5.0} else {4.0};
                c.round_rect((p(x-r),p(y-r),p(x+r),p(y+r)),p(r),ink,ink,1.0,None);
                hits.kn_tracks.push((option,count,i,rect(left,top+23.0,end+1.0,top+43.0)));
                px(left-5.0)
            }
            None if kind == RowKind::Action => {""")
    add(paint,(HERE/"kn_tracks.rs").read_text(encoding='utf8'))
    add(look,(HERE/"kn_slide_input.rs").read_text(encoding='utf8'))
    change(look, "pub(super) struct Place {\n","pub(super) struct Place {\n    pub(super) kn_slide: Option<dmenu::KnTrack>,\n")
    change(look,'''    let mut kinds = vec![dmenu::RowKind::Plain; lines.len()];''',
           '''    let mut kinds = vec![dmenu::RowKind::Plain; lines.len()];
    for &(line,item) in &line_items {
        if let Item::Opt(o) = item
            && kn_can_slide(&s.opts[o])
            && let Some(Line::Row{value, values, dim:false, control:Control::Choice,..})=lines.get_mut(line) {
            let mut index=menu::index(s.opts[o].wanted);
            if let Some(t)=s.menu.look.kn_slide.filter(|t| t.tab==tab && t.row==line && t.option==o && t.index<values.len()) {
                index=t.index;
                *value=values[t.index].clone();
            }
            kinds[line]=dmenu::RowKind::KnLevel{option:o,index,count:values.len()};
        }
    }''')
    change(look,'''    let notches = mouse::take_menu_wheel();
    if menu::rebinding(s).is_some() { return false; }''','''    let notches = mouse::take_menu_wheel();
    if let Some(t) = s.menu.look.kn_slide {
        if notches != 0 || !clicks.is_empty() || kn_cancelled() {
            s.menu.look.kn_slide=None;
            return true;
        }
        let Some((x,_))=cursor_on_output() else {s.menu.look.kn_slide=None;return true;};
        return kn_hold(s,t,x,left_button_down());
    }
    if menu::rebinding(s).is_some() { return false; }''')
    change(look,'''    let mut changed = false;
    if studio::active(s) && notches != 0 {''','''    if notches==0 && !studio::active(s) && !super::tools::list_open()
        && let Some((at,size))=clicks.first().copied()
        && let Some(point)=dmenu::painted_output().and_then(|out|client_to_output(at,size,out))
        && let Some(t)=dmenu::kn_at(point) {
        if kn_cancelled() {return false;}
        return kn_hold(s,t,point.0,left_button_down());
    }
    let mut changed = false;
    if studio::active(s) && notches != 0 {''')
    change(menu,'''    let before_pad = s.menu.last_pad_buttons;''','''    if s.menu.look.kn_slide.is_some() && held != 0 {
        s.menu.look.kn_slide=None;
        if held & BACK != 0 {
            s.menu.held=held;
            mouse::clear_menu_clicks();
            show(s);
            return true;
        }
    }
    let before_pad = s.menu.last_pad_buttons;''')
    change(menu,"pub(super) fn close(s: &mut State) {","pub(super) fn close(s: &mut State) {\n    s.menu.look.kn_slide=None;")
