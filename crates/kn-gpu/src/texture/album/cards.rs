// Generated light/dark text panels only. No underlying game textures.
// Slice: start, compressed bytes, inflated bytes. Order: zh-CN, zh-TW.
use super::{Poster, Slice};

pub(super) static BYTES: &[u8] = include_bytes!("captions.bc.z");

#[rustfmt::skip]
pub(super) static POSTERS: &[Poster] = &[
    // Itali RSX / 义塔力 RSX / 義塔力 RSX
    Poster { name: "italirsx", key: 0x565f_daa4_db93_80d5, bc: 16,
        digest: "6c280cd8c3e2583e22db6168338418f797379e6b4862ef91c93a8001e2a1d2ae",
        layers: [Slice(0, 12591, 17257), Slice(12591, 11978, 17257)] },
    // Tempesta / 风暴 / 風暴
    Poster { name: "tempesta", key: 0x0def_4790_5bce_2863, bc: 8,
        digest: "654b465ad7fab05fec4e3342b63d1c7b550e97b417eca17fb9626612a25cd488",
        layers: [Slice(24569, 4563, 7925), Slice(29132, 4549, 7925)] },
    // Toros / 奔牛 / 奔牛
    Poster { name: "toros", key: 0x75a6_0a7a_abe7_ed0f, bc: 8,
        digest: "103d53c85816e83ccc772372b446138df64a50b504440b1a3f43d43f421d3a61",
        layers: [Slice(33681, 9102, 36609), Slice(42783, 9404, 36609)] },
    // Bravado HFR / 铁腕地狱火 / 鐵腕地獄火
    Poster { name: "gauntlet4", key: 0x7ffd_8f51_4648_70ec, bc: 16,
        digest: "6c31a7300853fe7f5b193746ff22d1b2a4bccef271cb88994c55ee649d76c405",
        layers: [Slice(52187, 14765, 71865), Slice(66952, 15305, 71865)] },
    // Furia / 狂热 / 狂熱
    Poster { name: "furia", key: 0xabff_dfd7_0002_3026, bc: 8,
        digest: "acc81f851350b38ef9d3670e06844eeb212a514ddd668bab2827beadf323c07b",
        layers: [Slice(82257, 7229, 32513), Slice(89486, 7619, 32513)] },
    // Growler / 嚎叫者 / 嚎叫者
    Poster { name: "growler", key: 0xd674_2b98_19bd_167b, bc: 16,
        digest: "d2b4cb089d6b6ee2f85ce7eeb346376743167e6828d3139d4e373d028ed7386d",
        layers: [Slice(97105, 18362, 68317), Slice(97105, 18362, 68317)] },
    // Windsor / 温莎敞篷版 / 溫莎敞篷版
    Poster { name: "windsor2", key: 0x0000_5555_0000_0000, bc: 8,
        digest: "01c45047a09231c7dc12e0e743a3740b8d1598a1133d2291926dec5266dbded5",
        layers: [Slice(115467, 5228, 23557), Slice(120695, 5448, 23557)] },
    // Infernus / 炼狱魔 / 煉獄魔
    Poster { name: "infernus2", key: 0xa28a_a1d5_9875_515b, bc: 16,
        digest: "5deb3aad293848a15d559d70958f6c34eceeb93381dd0036aff64f6d7f7a32de",
        layers: [Slice(126143, 18765, 30725), Slice(144908, 18764, 30725)] },
    // Zorrusso / 佐路索 / 佐路索
    Poster { name: "zorrusso", key: 0x5833_b6a8_2a55_56b4, bc: 16,
        digest: "735d42ef89c8955b12c8ed28b9f8ce44c4fdfa1603e58c5ac437966e830f8cf4",
        layers: [Slice(163672, 8733, 40965), Slice(163672, 8733, 40965)] },
    // Vitello / 小牛 / 小牛
    Poster { name: "vitello", key: 0xa134_777f_c69c_b5ed, bc: 8,
        digest: "80fa874e51e41e4aff0c206b40a0e4fec2a450ea9b50749791329ba00963d7de",
        layers: [Slice(172405, 4081, 7589), Slice(172405, 4081, 7589)] },
    // Jugular / 扼喉 / 扼喉
    Poster { name: "jugular", key: 0xff1e_01aa_3946_eb38, bc: 16,
        digest: "d8b6eaab09033476ea01bc7abff44ad766c5450758c273958470fbe7fbe51644",
        layers: [Slice(176486, 22959, 36869), Slice(176486, 22959, 36869)] },
    // Banshee / 女妖 / 女妖
    Poster { name: "banshee", key: 0x5555_5555_ffff_0000, bc: 8,
        digest: "e84ae494c104637896f612bf88c2de1681ef70108816b80ecd02beac8cd0b5d3",
        layers: [Slice(199445, 3745, 26629), Slice(203190, 3870, 26629)] },
    // Thrax / 特拉克斯 / 特拉克斯
    Poster { name: "thrax", key: 0xf57e_2a42_7987_bca2, bc: 16,
        digest: "58c4f10760d65044ff43476f17acc54fa01d259eefb0d23670694ec7fac24648",
        layers: [Slice(207060, 20795, 32773), Slice(207060, 20795, 32773)] },
    // Jubilee / 吉伯力 / 吉伯力
    Poster { name: "jubilee", key: 0x2a5d_5757_30e5_8c35, bc: 8,
        digest: "fd4069c203e2b64859f38b62e02deb99231120a838da91e23438de202f3424da",
        layers: [Slice(227855, 7871, 32973), Slice(235726, 8199, 32973)] },
    // Coquette D10 / 艳妇 D10 / 豔婦 D10
    Poster { name: "coquette4", key: 0x5b63_6550_0626_3a23, bc: 16,
        digest: "f52afaa1a787149111b02b60bf79642881cd3413899142f264c05557b6416861",
        layers: [Slice(243925, 6625, 39605), Slice(250550, 7203, 39605)] },
    // Dubsta / 迪布达 / 迪布達
    Poster { name: "dubsta", key: 0x0000_0000_0000_0000, bc: 8,
        digest: "49e298de1f4bf70b442ac5642213f6cd1555e63380cde301dd0e61fd72730a36",
        layers: [Slice(257753, 4366, 20485), Slice(262119, 4581, 20485)] },
    // Mamba GT / 曼巴 GT / 曼巴 GT
    Poster { name: "mambagt", key: 0x40bf_55d7_72cf_eed1, bc: 8,
        digest: "10d7a89cece789538aef803c12c162cd7b132110ac50b6ff3f05b68fb6fe4e1a",
        layers: [Slice(266700, 3705, 30725), Slice(270405, 3763, 30725)] },
    // Paragon / 帕拉贡 / 帕拉貢
    Poster { name: "paragon", key: 0x3faa_7f55_d69b_8bec, bc: 8,
        digest: "d0b35b75a42be32e80e1757049d806268b307bc5de93017b0bcd5ce869f6a209",
        layers: [Slice(274168, 6539, 32845), Slice(280707, 6963, 32845)] },
    // Baller / 行者 / 行者
    Poster { name: "baller", key: 0xd14f_c9d2_2b36_08f0, bc: 16,
        digest: "d5c7a693a14721514fdb6f54c0c84d6e7c6ea2f7550d4261532ae7fe018397e4",
        layers: [Slice(287670, 3809, 19877), Slice(287670, 3809, 19877)] },
    // Hellion 4x4 / 恶人 / 惡人
    Poster { name: "hellion", key: 0x5e82_3ed2_7317_7250, bc: 16,
        digest: "3a4480c93a0287737a39d90108723e71e701527857957fc9bcc95218d35636cf",
        layers: [Slice(291479, 13760, 69261), Slice(305239, 14434, 69261)] },
    // Bandito / 匪徒 / 匪徒
    Poster { name: "bandito", key: 0x0953_331e_5d02_6e10, bc: 16,
        digest: "aae8f3a7973ce2aec9151900ee6e1ebd5a2917a9dbd54b4cd89342d13665cc41",
        layers: [Slice(319673, 12847, 65933), Slice(332520, 13482, 65933)] },
    // Vamos / 瓦魔狮 / 瓦魔獅
    Poster { name: "vamos", key: 0x0565_205b_4816_6a40, bc: 16,
        digest: "cb3840d98f0213a1df0fd25dcfc34070e067fea237bd20d0c680e7b6b796795d",
        layers: [Slice(346002, 8788, 61445), Slice(354790, 8888, 61445)] },
    // Futo / 福多 / 福多
    Poster { name: "futo", key: 0xa9e6_c0e7_3393_ace4, bc: 16,
        digest: "8daade498f46325d94156968a857cb85691a3a1b19f8a50c6f2dd0e70bb25cc8",
        layers: [Slice(363678, 8570, 26789), Slice(372248, 9007, 26789)] },
    // Yosemite 1500 / 约塞米蒂 1500 / 約塞米蒂 1500
    Poster { name: "yosemite1500", key: 0xc076_b99d_18f8_cd36, bc: 16,
        digest: "ad8e1570530a13eaae78d402ae4fa4ea366773ddd1b4d93e3ff8e970f7cb46c7",
        layers: [Slice(381255, 50428, 96005), Slice(431683, 50542, 96005)] },
];
