// A live control status, independent of the performance overlay.
fn kn_words(en: &'static str, zh: &'static str, tw: &'static str) -> &'static str {
    match darner_core::i18n::language() {
        "zh-CN" => zh,
        "zh-TW" => tw,
        _ => en,
    }
}
fn kn_dial_page(levels: [u8; 2]) -> Page {
    let mut p = Page::wide(32.0);
    let cyan = [0x24, 0xd7, 0xee];
    let orange = [0xff, 0xae, 0x50];
    p.more(0.40);
    let header = p.more(1.25);
    p.words(
        [1., header],
        [30., 1.20],
        kn_words(
            "F5   Trigger pressure    /    Shift: 1%",
            "F5   扳机调压    /    Shift 微调 1%",
            "F5   扳機調壓    /    Shift 微調 1%",
        ),
        How::of(cyan).em(0.83).bold(),
    );
    let names = [
        kn_words(
            "LT   RMB + wheel",
            "左圈   右键 + 滚轮",
            "左圈   右鍵 + 滾輪",
        ),
        kn_words(
            "RT   LMB + wheel",
            "右圈   左键 + 滚轮",
            "右圈   左鍵 + 滾輪",
        ),
    ];
    for (i, &n) in levels.iter().enumerate() {
        let y = p.more(1.55);
        p.words(
            [1., y],
            [13.4, 1.25],
            names[i],
            How::of(TEXT).em(0.8).bold(),
        );
        p.fill([14.7, y + 0.48], [11.6, 0.3], [0x25, 0x43, 0x55]);
        if n != 0 {
            p.fill(
                [14.7, y + 0.48],
                [11.6 * f32::from(n.min(100)) * 0.01, 0.3],
                [cyan, orange][i],
            );
        }
        p.words(
            [26.9, y],
            [4.7, 1.25],
            format!("{n}%"),
            How::of([cyan, orange][i]).em(0.89).bold(),
        );
    }
    let y = p.more(1.25);
    p.words(
        [1., y],
        [30., 1.1],
        kn_words(
            "Release to hold   /   F5 to clear",
            "松手保持   /   再按 F5 归零退出",
            "放開保持   /   再按 F5 歸零退出",
        ),
        How::of(TEXT).em(0.75),
    );
    p.fill([0., 0.], [0.20, p.size[1]], cyan);
    p
}

fn kn_wheel_page(rod: bool) -> Page {
    let mut p = Page::wide(29.);
    let text = if rod {
        kn_words(
            "Reel: wheel down   /   up to stop",
            "滚轮向下收线   /   向上急停",
            "滾輪向下收線   /   向上急停",
        )
    } else {
        kn_words(
            "Scroll text   /   wheel or I, K",
            "上下滚动文字   /   滚轮或 I、K",
            "上下捲動文字   /   滾輪或 I、K",
        )
    };
    p.more(1.9);
    p.fill([0., 0.], [0.20, p.size[1]], [0x24, 0xd7, 0xee]);
    p.words([1., 0.25], [27., 1.4], text, How::of(TEXT).em(0.8).bold());
    p
}

#[cfg(test)]
#[test]
fn kn_classic_dial_and_wheel_without_performance_hud() {
    let mut n = Notices::default();
    assert!(n.page().is_none());
    for levels in [[0, 0], [35, 68], [100, 100]] {
        n.kn_dial = Some(levels);
        assert!(n.page().unwrap().size[1] > 5.);
    }
    n.kn_dial = None;
    for k in [1, 2] {
        n.kn_wheel = k;
        assert!(n.page().is_some());
    }
    n.kn_wheel = 0;
    assert!(n.page().is_none());
}
