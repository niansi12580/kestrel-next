"""Route Kestrel's existing story model through the native menu layout."""
from .migrate import HERE,read


def adapt(change,add,menu_test):
    look="panels/f1/look.rs"
    menu="panels/f1/menu.rs"
    state="panels/f1/mod.rs"
    # This is NOT a settings Opt. Session-only state must never enter
    # settings.ini, graphics profiles, auto-optimization or undo history.
    change(state, "struct State {","struct State {\n    story:crate::story::Deck,")
    change(state,"let mut s = State { file: file::File::parse(&text),",
           "let mut s = State { story:crate::story::Deck::default(),file: file::File::parse(&text),")
    change(look,"    Neural(&'static str),", "    Neural(&'static str),\n    KnStory(crate::story::Tool),")
    change(look,'const TRAINER: &str = "look.tab.trainer";',
           '''const KN_STORY:&str="kn.f10.story";
const TRAINER: &str = "look.tab.trainer";''')
    change(look,'    if !crate::panels::f1::base::trainer::locked() {',
           '''    if s.story.visible() {
        tabs.insert(after_controls,Tab{name:KN_STORY,sections:vec![Section{
            title:KN_STORY,items:s.story.rows().into_iter().map(Item::KnStory).collect()
        }]});
        for page in &mut tabs {
            if page.name==QUICK || page.name=="look.tab.controls" {
                let item=Item::KnStory(crate::story::Tool::Strength);
                if page.name==QUICK {
                    if let Some(first)=page.sections.first_mut() {first.items.push(item);}
                } else {page.sections.insert(0,Section{title:KN_STORY,items:vec![item]});}
            }
        }
    } else if !crate::story::requested() && !crate::kn_vr_requested() && !crate::panels::f1::base::trainer::locked() {''')
    change(look,'!crate::panels::f1::base::trainer::locked() && !crate::panels::f1::base::trainer::in_group(i)',
           '!s.story.visible() && !crate::story::requested() && !crate::kn_vr_requested() && !crate::panels::f1::base::trainer::locked() && !crate::panels::f1::base::trainer::in_group(i)')
    change(look, '"look.tab.advanced", TRAINER, ONLINE];','"look.tab.advanced", KN_STORY, TRAINER, ONLINE];')
    change(look, 'fn t(key: &str) -> &str {','''fn t(key: &str) -> &str {
    if key==KN_STORY{return crate::story::Deck::page_name()}''')
    change("panels/f1/base/ready.rs","Item::Start(_) | Item::Neural(_) => true,",
           "Item::Start(_) | Item::Neural(_) | Item::KnStory(_) => true,")
    change(look,"        Item::Neural(k) => neural::label(k),",
           "        Item::KnStory(t)=>t.label().to_owned(),\n        Item::Neural(k) => neural::label(k),")
    key='        Item::Neural(k) => {\n            let r = neural::row(k);'
    change(look,key,'''        Item::KnStory(t) if !t.action() && !t.toggle() && s.story.count(t)>0 =>
            Some((s.story.count(t),s.story.current(t))),
        Item::KnStory(_)=>None,
''' + key)
    key='        Item::Neural(k) => {\n            s.menu.note = neural::set'
    change(look,key,'''        Item::KnStory(t) => kn_story_apply(s,t,to),
'''+key)
    key="            Some(&Item::Neural(k)) => {"
    change(look,key,'''            Some(&Item::KnStory(tool)) => {
                if tool.action() {
                    if act & CONFIRM ==0 {s.story.disarm();}
                    else {
                        s.story.trigger(tool);
                        if tool==crate::story::Tool::TrainingPage {kn_story_home(s);}
                    }
                }else{
                    let n=s.story.count(tool);
                    if n!=0 {
                        let next=if act&RESET!=0 {0}else{(s.story.current(tool)+if back{n-1}else{1})%n};
                        kn_story_apply(s,tool,next);
                    }
                }
            }
'''+key)
    # Disarm as soon as focus leaves the action. Do not wait for the next
    # script tick. An old confirmation must not follow a page change.
    change(look,"    if studio::active(s){studio::act(s,act);return}",
           """    if act & (BACK|UP|DOWN|PREV_PAGE|NEXT_PAGE|RESET_ALL)!=0 {s.story.disarm();}
    if studio::active(s){s.story.disarm();studio::act(s,act);return}""")
    anchor="            if s.menu.look.row[tab] != item || s.menu.look.bar.is_some() {"
    for follow in ("s.menu.note = None;", "s.menu.look.row[tab] = item;"):
        change(look,anchor+"\n                "+follow,anchor+"\n                s.story.disarm();\n                "+follow)
    change(look,"fn click_inner(s: &mut State, hit: dmenu::Hit) {",
           """fn click_inner(s: &mut State, hit: dmenu::Hit) {
    if !matches!(hit,dmenu::Hit::Row{..}){s.story.disarm();}""")
    # Only a positive click on an action, Enter or gamepad A confirms.
    # Holding a navigation arrow must never confirm a save-changing action.
    change(look,"            if tag && let Some(&Item::Trainer(i)) = list.get(item) {",
           """            if !back && (matches!(list.get(item),Some(Item::KnCenter))
                || matches!(list.get(item),Some(Item::KnStory(t)) if t.action())) {
                act_on(s, CONFIRM);
                return;
            }
            if tag && let Some(&Item::Trainer(i)) = list.get(item) {""")
    anchor="                Item::Neural(k) => {\n                    let r = neural::row(k);"
    change(look,anchor,'''                Item::KnStory(t)=>{
                    let v=s.story.snapshot();
                    let (value,tone,_,_)=v.row(t,None);
                    let control=if let crate::story::Tone::Switch(on)=tone {Control::Switch(on)}else{Control::Choice};
                    let values=if !t.action() && !t.toggle(){
                        (0..s.story.count(t)).map(|i|v.row(t,Some(i)).0).collect()
                    }else{Vec::new()};
                    Line::Row{label:t.label().to_owned(),value,values,control,dim:false,pending:false}
                }
'''+anchor)
    anchor="        Some(&Item::Neural(k)) => {\n            let r = neural::row(k);"
    change(look,anchor,'''        Some(&Item::KnStory(t))=>{
            let v=s.story.snapshot();
            let (status,_)=v.status(t);
            let options=(0..s.story.count(t)).map(|i|(v.row(t,Some(i)).0,i==s.story.current(t))).collect();
            (t.label().to_owned(),t.about().to_owned(),options,vec![status])
        }
'''+anchor)
    change(look,"        tags[line] = row;",'''        if let Item::KnStory(t)=item {
            let (_,_,badge,tone)=s.story.snapshot().row(t,None);
            if !badge.is_empty(){
                let _=tone;
                row.push((badge.to_owned(),dmenu::Mark::Quiet));
            }
        }
        tags[line] = row;''')
    change(look,'    let mut kinds = vec![dmenu::RowKind::Plain; lines.len()];',
           '''    let mut kinds = vec![dmenu::RowKind::Plain; lines.len()];
    for &(line,item) in &line_items {
        if let Item::KnStory(t)=item && t.action() {kinds[line]=dmenu::RowKind::Action;}
    }''')
    change(look,"pub(super) fn show(s: &State) -> bool {",
           '''pub(super) fn show(s: &State) -> bool {
    if s.story.visible(){
        s.story.show_story(super::menu_open() && !studio::active(s) && tabs(s).get(s.menu.look.tab).is_some_and(|p|p.name==KN_STORY));
    }''')
    change(menu,"pub(super) fn close(s: &mut State) {","""pub(super) fn close(s: &mut State) {
    s.story.disarm();
    s.story.show_story(false);""")
    change(menu,"    } else if s.menu.open && super::look::studio::animate(s,false) {show(s);}",
           """    } else if s.menu.open && (super::look::studio::animate(s,false) ||
        s.story.visible() && s.story.refresh_due(std::time::Instant::now()) && super::look::kn_story_page(s)) {show(s);}""")
    add(look,'''pub(super) fn kn_story_page(s:&State)->bool{
        !studio::active(s) && tabs(s).get(s.menu.look.tab).is_some_and(|page|page.name==KN_STORY ||
            page.sections.iter().any(|section|section.items.iter().any(|i|matches!(i,Item::KnStory(_)))))
    }''')
    add(look,'''fn kn_story_home(s:&mut State){
    let tab=s.menu.look.tab;
    if s.menu.look.row.len()<=tab{s.menu.look.row.resize(tab+1,0);}
    s.menu.look.row[tab]=0;
    s.menu.look.top=None;
    s.menu.look.choosing=None;
    s.menu.note=None;
}
fn kn_story_apply(s:&mut State,t:crate::story::Tool,to:usize){
    if to>=s.story.count(t)||t.action(){return}
    s.story.apply(t,to);
    if t==crate::story::Tool::Group{kn_story_home(s);}
}''')
    if menu_test:
        add(look,read(HERE/"story_menu_test.rs"))
