use super::*;
use kn_formats::texture::{Desc, Dimension};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT;

fn layout(bc: usize) -> Layout {
    Layout::new(&Desc {
        dimension: Dimension::Tex2d,
        width: 512,
        height: 512,
        depth: 1,
        mips: 1,
        element_bytes: bc as u32,
        block: 4,
        samples: 1,
        swizzle: Swizzle::SW_64KB_D,
    })
    .unwrap()
}

fn footprint(bc: usize) -> Part {
    Part {
        mip: 0,
        slice: 0,
        rows: 128,
        footprint: Placed {
            Offset: 0,
            Footprint: Footprint {
                Format: DXGI_FORMAT(if bc == 8 { 71 } else { 98 }),
                Width: 512,
                Height: 512,
                Depth: 1,
                RowPitch: 128 * bc as u32,
            },
        },
    }
}

#[test]
fn only_chinese_catalogs_select_translations() {
    for (tag, _) in kn_core::i18n::languages() {
        let expected = match tag {
            "zh-CN" => Locale::Simplified,
            "zh-TW" => Locale::Traditional,
            _ => Locale::Original,
        };
        assert_eq!(locale(tag), expected, "{tag}");
    }
    for tag in [
        "",
        "jp",
        "en-US",
        "en",
        "zh-unknown",
        "zh",
        "auto",
        "system",
    ] {
        assert_eq!(locale(tag), Locale::Original);
    }
}

#[test]
fn every_caption_is_bounded_and_english_is_bit_exact() {
    use std::collections::HashSet;
    let mut names = HashSet::new();
    let mut keys = HashSet::new();
    let mut digests = HashSet::new();
    assert!(cards::POSTERS.len() >= 8);
    for p in cards::POSTERS {
        assert!(names.insert(p.name) && keys.insert(p.key));
        assert!(digests.insert(blake3::Hash::from_hex(p.digest).unwrap()));
        let orig = vec![0x55u8; BLOCKS * BLOCKS * p.bc];
        for lang in [Locale::Original, Locale::Simplified, Locale::Traditional] {
            let mut work = orig.clone();
            assert!(paint(p, lang, &mut work));
            assert_eq!(work == orig, lang == Locale::Original);
            if let Some(panel) = p.artwork(lang) {
                let mut used = vec![false; orig.len()];
                panels(&panel, p.bc, |at, data| {
                    assert_eq!(at % p.bc, 0);
                    assert_eq!(data.len() % p.bc, 0);
                    assert!(at % (128 * p.bc) + data.len() <= 128 * p.bc);
                    for hit in &mut used[at..at + data.len()] {
                        assert!(!*hit);
                        *hit = true;
                    }
                    assert_eq!(&work[at..at + data.len()], data);
                })
                .unwrap();
                assert!(used.iter().filter(|&&yes| yes).count() < orig.len() / 2);
                assert!(
                    used.iter()
                        .enumerate()
                        .all(|(i, &hit)| hit || work[i] == orig[i])
                );
                assert!(panels(&panel[..panel.len() - 1], p.bc, |_, _| {}).is_none());
                assert!(!paint(p, lang, &mut work[1..]));
            }
        }
    }
    for name in [
        "italirsx",
        "tempesta",
        "toros",
        "gauntlet4",
        "furia",
        "growler",
        "windsor2",
        "infernus2",
    ] {
        assert!(names.contains(name));
    }
}

#[test]
fn malformed_rects_or_unrelated_textures_are_never_written() {
    for bytes in [
        &[][..],
        &[0],
        &[1, 0, 0, 0, 1],
        &[1, 127, 0, 2, 1],
        &[1, 0, 127, 1, 2],
        &[1, 0, 0, 1, 1, 2],
        &[255],
    ] {
        assert!(panels(bytes, 8, |_, _| panic!("invalid panel")).is_none());
    }
    for bc in [8, 16] {
        let l = layout(bc);
        let mut part = footprint(bc);
        let mut data = vec![0; l.size as usize];
        let magic = cards::POSTERS.iter().find(|p| p.bc == bc).unwrap().key;
        data[32..40].copy_from_slice(&magic.to_le_bytes());
        assert_eq!(key(&data), Some(magic));
        // Even a matching quick key without the full digest is not a match.
        assert!(identify(&data, bc).is_none());
        assert!(identify(&data[1..], bc).is_none());
        let mut dest = vec![0x5e; data.len()];
        assert_eq!(eligible(&l, &part), Some(bc));
        assert!(caption(&l, &data, &part, &mut dest).is_none());
        assert!(dest.iter().all(|&x| x == 0x5e));
        part.footprint.Footprint.Format = DXGI_FORMAT(28);
        assert_eq!(eligible(&l, &part), None);
        part = footprint(bc);
        part.footprint.Footprint.RowPitch += 256;
        assert_eq!(eligible(&l, &part), None);
        part = footprint(bc);
        part.mip = 1;
        assert_eq!(eligible(&l, &part), None);
        part = footprint(bc);
        part.slice = 1;
        assert_eq!(eligible(&l, &part), None);
        let mut multi = l.desc;
        multi.mips = 2;
        assert_eq!(
            eligible(&Layout::new(&multi).unwrap(), &footprint(bc)),
            None
        );
        multi.mips = 1;
        multi.swizzle = Swizzle::SW_64KB_S;
        assert_eq!(
            eligible(&Layout::new(&multi).unwrap(), &footprint(bc)),
            None
        );
    }
}

#[test]
fn live_changes_retry_and_do_not_keep_or_repaint_recycled_resources() {
    let watches = Watches::new();
    let a = Arc::new(1usize);
    let b = Arc::new(2usize);
    let p = &cards::POSTERS[0];
    let make = || {
        Some(Box::new(Print {
            poster: p,
            footprint: footprint(p.bc).footprint.Footprint,
            original: Arc::new(vec![12; BLOCKS * BLOCKS * p.bc]),
            shown: Locale::Original,
        }))
    };
    watches.observe(&a, make());
    watches.observe(&b, make());
    watches.refresh(Locale::Original, |_, _, _| panic!("already original"));
    let mut ran = Vec::new();
    watches.refresh(Locale::Simplified, |owner, _, _| {
        ran.push(*owner);
        *owner == 1
    });
    assert_eq!(ran, [1, 2]);
    watches.refresh(Locale::Simplified, |owner, _, _| {
        ran.push(*owner);
        true
    });
    assert_eq!(ran, [1, 2, 2]);
    watches.refresh(Locale::Simplified, |_, _, _| panic!("already localized"));
    watches.observe(&a, None);
    watches.refresh(Locale::Traditional, |owner, _, _| {
        ran.push(*owner);
        true
    });
    assert_eq!(ran, [1, 2, 2, 2]);
    assert_eq!(Arc::strong_count(&b), 1);
    drop(b);
    watches.refresh(Locale::Original, |_, _, _| panic!("dropped or reused"));
    assert_eq!(watches.status.load(Ordering::Acquire), EMPTY);
}

// Optional local acceptance: only read an installed UI store and a manifest
// of identifiers, offsets, sizes and expected digests. No image files emitted.
#[test]
#[ignore = "isolated phone album regression; needs the local UI store and expected digest manifest"]
fn phone_album_real_uploads() {
    use std::io::{Read, Seek, SeekFrom};
    use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_12_0;
    use windows::Win32::Graphics::Direct3D12::*;
    use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;
    use windows::Win32::Graphics::Dxgi::{
        CreateDXGIFactory2, DXGI_CREATE_FACTORY_FLAGS, IDXGIAdapter, IDXGIFactory4,
    };
    let file = std::env::var_os("KN_ALBUM_TEST_STORE").unwrap();
    let mut file = std::fs::File::open(file).unwrap();
    let tests = std::fs::read_to_string(std::env::var_os("KN_ALBUM_TEST_CASES").unwrap()).unwrap();
    let bcpack = kn_formats::bcpack::Tables::builtin().unwrap();
    let device = unsafe {
        // SAFETY: create a private WARP device, not the game's device.
        let factory = CreateDXGIFactory2::<IDXGIFactory4>(DXGI_CREATE_FACTORY_FLAGS(0)).unwrap();
        let adapter = factory.EnumWarpAdapter::<IDXGIAdapter>().unwrap();
        let mut d: Option<ID3D12Device> = None;
        D3D12CreateDevice(&adapter, D3D_FEATURE_LEVEL_12_0, &mut d).unwrap();
        d.unwrap()
    };
    let mut tags: Vec<_> = kn_core::i18n::languages().map(|(lang, _)| lang).collect();
    tags.extend(["en", "zh-CN", "en", "zh-TW", "zh-CN", "en"]);
    let mut count = 0;
    let mut refreshed = 0;
    let mut seen = std::collections::HashSet::new();
    assert_eq!(tests.lines().count(), cards::POSTERS.len());
    for line in tests.lines() {
        let fields: Vec<_> = line.split('\t').collect();
        let [
            name,
            offset,
            len,
            compression,
            format,
            raw,
            original,
            cn,
            tw,
        ] = fields[..]
        else {
            panic!("bad manifest")
        };
        assert!(seen.insert(name));
        let n = len.parse::<usize>().unwrap();
        assert!(n > 0 && n <= 1024 * 1024);
        let format = format.parse::<i32>().unwrap();
        let bc = match format {
            71 => 8,
            98 => 16,
            _ => panic!(),
        };
        let l = layout(bc);
        let mut bytes = vec![0; n];
        file.seek(SeekFrom::Start(offset.parse().unwrap())).unwrap();
        file.read_exact(&mut bytes).unwrap();
        let mut source = vec![0; l.size as usize];
        match compression {
            "32" => {
                let (r, rc) = zlib_rs::decompress_slice(
                    &mut source,
                    &bytes,
                    zlib_rs::InflateConfig::default(),
                );
                assert_eq!(rc, zlib_rs::ReturnCode::Ok);
                assert_eq!(r.len(), l.size as usize);
            }
            "4" => kn_formats::bcpack::decode(1, &bytes, &mut source, &bcpack).unwrap(),
            _ => panic!("unexpected format"),
        }
        let digest = |b: &[u8]| blake3::hash(b).to_hex().to_string();
        assert_eq!(digest(&source), raw);
        let mut bad = source.clone();
        bad[257] ^= 1;
        assert!(identify(&bad, bc).is_none());
        let watches = Watches::new();
        let owner = Arc::new(());
        let mut resident = vec![0; source.len()];
        for fmt in [format, format - 1, format + 1] {
            let mut part = footprint(bc);
            let desc = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                Width: 512,
                Height: 512,
                DepthOrArraySize: 1,
                MipLevels: 1,
                Format: DXGI_FORMAT(fmt),
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                ..Default::default()
            };
            let mut total = 0;
            // SAFETY: one subresource and space for each output.
            unsafe {
                device.GetCopyableFootprints(
                    &desc,
                    0,
                    1,
                    512,
                    Some(&mut part.footprint),
                    Some(&mut part.rows),
                    None,
                    Some(&mut total),
                );
            }
            assert_eq!(part.footprint.Offset, 512);
            assert_eq!(eligible(&l, &part), Some(bc));
            assert!(total >= l.size);
            for &tag in &tags {
                kn_core::i18n::set_language(Some(tag));
                let want = match tag {
                    "zh-CN" => cn,
                    "zh-TW" => tw,
                    _ => original,
                };
                let mut upload = vec![0x6a; source.len() + 1024];
                let print = crate::texture::detile_into(
                    &l,
                    &source,
                    upload.as_mut_ptr(),
                    std::slice::from_ref(&part),
                )
                .unwrap()
                .unwrap();
                assert_eq!(print.poster.name, name);
                assert_eq!(digest(&print.original), original);
                let copied = &upload[512..512 + source.len()];
                assert_eq!(digest(copied), want, "{name} {fmt} {tag}");
                assert!(
                    upload[..512]
                        .iter()
                        .chain(&upload[512 + source.len()..])
                        .all(|&v| v == 0x6a)
                );
                if count % tags.len() == 0 {
                    resident.copy_from_slice(copied);
                    watches.observe(&owner, Some(print));
                }
                watches.refresh(current(), |_, photo, lang| {
                    resident.copy_from_slice(&photo.original);
                    refreshed += 1;
                    paint(photo.poster, lang, &mut resident)
                });
                assert_eq!(digest(&resident), want, "live {name} {tag}");
                count += 1;
            }
        }
        assert_eq!(digest(&source), raw);
        println!("MATCH {name} stock/cn/tw/reference OK");
    }
    kn_core::i18n::set_language(Some("en"));
    println!(
        "PASS: {} vehicle photos, {count} D3D12 WARP footprints / locale cases, {refreshed} resident updates; original data unchanged",
        seen.len()
    );
}
