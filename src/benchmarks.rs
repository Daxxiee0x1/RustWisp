use crate::{store::sqlite::LocalStore, types::Jid};
use std::{hint::black_box, time::Instant};
fn measure(label: &str, mut f: impl FnMut()) {
    let mut times = vec![];
    for _ in 0..21 {
        let t = Instant::now();
        f();
        times.push(t.elapsed().as_micros())
    }
    times.sort_unstable();
    println!(
        "{label} microseconds: median={} p95={} max={}",
        times[10], times[19], times[20]
    );
}
#[test]
#[ignore]
fn synthetic_benchmark() {
    let dir = std::env::temp_dir().join(format!("rustwisp-bench-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    for chats in [100, 1000] {
        let path = dir.join(format!("{chats}.db"));
        let t = Instant::now();
        drop(LocalStore::open(&path).unwrap());
        println!("{chats} chats: empty schema {} us", t.elapsed().as_micros());
        let db = rusqlite::Connection::open(&path).unwrap();
        db.execute_batch(&format!("BEGIN; WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x+1 FROM n WHERE x<{chats}) INSERT INTO chats(jid,name,last_ts) SELECT x||'@g.us','Group',x FROM n; WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x+1 FROM n WHERE x<{}) INSERT INTO messages(id,chat_jid,sender,from_me,body,ts,media_path) SELECT 'm'||x, (1+(x%{chats}))||'@g.us','member',0,'Test',x/1000,CASE WHEN x%4=0 THEN 'example.webp' END FROM n; COMMIT;",chats*100)).unwrap();
        for line in db.prepare("EXPLAIN QUERY PLAN SELECT * FROM messages WHERE chat_jid='1@g.us' ORDER BY ts DESC,rowid DESC LIMIT 80").unwrap().query_map([],|r|r.get::<_,String>(3)).unwrap(){println!("{}",line.unwrap());}
        drop(db);
        drop(LocalStore::open(&path).unwrap());
        measure("warm open", || {
            black_box(LocalStore::open(&path).unwrap());
        });
        let store = LocalStore::open(&path).unwrap();
        measure("list", || {
            black_box(store.list_chats().unwrap());
        });
        measure("20 switches", || {
            for i in 0..20 {
                black_box(
                    store
                        .load_messages(&Jid::new(format!("{}@g.us", 1 + i % 2)), 80)
                        .unwrap(),
                );
            }
        });
    }
    let img = image::DynamicImage::new_rgb8(1280, 720);
    let mut buf = std::io::Cursor::new(vec![]);
    img.write_to(&mut buf, image::ImageFormat::Jpeg).unwrap();
    let data = buf.into_inner();
    for blur in [false, true] {
        measure(if blur { "blur on" } else { "blur off" }, || {
            let rgba = black_box(
                crate::media_cache::decode_preview(std::io::Cursor::new(&data), 128 * 1024 * 1024)
                    .unwrap()
                    .thumbnail(640, 640)
                    .to_rgba8(),
            );
            if blur {
                black_box(
                    crate::media_cache::blur_pixels(rgba.width(), rgba.height(), &rgba, 8.0)
                        .unwrap(),
                );
            }
        });
    }
    for size in [50, 250, 1000] {
        let mut cache = crate::runtime::Groups::default();
        for key in ["a", "b"] {
            let n = cache.request(key).unwrap();
            cache.complete(
                n,
                crate::types::GroupInfoData {
                    jid: key.into(),
                    subject: String::new(),
                    description: String::new(),
                    participants: (0..size)
                        .map(|i| crate::types::GroupMemberInfo {
                            jid: i.to_string(),
                            display: String::new(),
                            phone_digits: String::new(),
                            lid_user: String::new(),
                            is_admin: false,
                            is_super_admin: false,
                        })
                        .collect(),
                    permissions: Default::default(),
                    disappearing_secs: 0,
                    i_am_admin: false,
                    i_am_participant: true,
                },
            );
        }
        measure(&format!("{size} participants, 20 cache lookups"), || {
            for key in ["a", "b"].into_iter().cycle().take(20) {
                assert!(cache.request(key).is_none());
                black_box(cache.get(key).unwrap());
            }
        });
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
#[ignore]
fn new_chat_scroll() {
    use crate::{runtime::ContactIndex, types::ContactRecord};
    for count in [100, 500, 1000, 5000, 10000] {
        let records: std::collections::HashMap<_, _> = (0..count)
            .map(|i| {
                let key = i.to_string();
                (
                    key.clone(),
                    ContactRecord {
                        key: key.clone(),
                        phone: key,
                        saved_name: format!("Contact {i}"),
                        username: String::new(),
                        push_name: String::new(),
                    },
                )
            })
            .collect();
        let query = black_box("contact");
        let mut index = ContactIndex::default();
        let first = index.search(&records, query, "");
        assert_eq!(first.len(), count);
        for cached in [false, true] {
            let mut samples = Vec::new();
            for start in 0..101 {
                let t = Instant::now();
                let offset = start % (count - 8);
                if cached {
                    let rows = index.search(&records, query, "");
                    black_box(&rows[offset..offset + 8]);
                } else {
                    let mut rows: Vec<_> = records
                        .values()
                        .filter(|r| !r.saved_name.trim().is_empty() && !r.phone.is_empty())
                        .filter(|r| r.saved_name.to_lowercase().contains(&query.to_lowercase()))
                        .map(|r| (&r.saved_name, &r.phone))
                        .collect();
                    rows.sort_unstable();
                    rows.dedup();
                    black_box(&rows[offset..offset + 8]);
                }
                samples.push(t.elapsed().as_nanos());
            }
            samples.sort_unstable();
            println!(
                "{count} contacts cached={cached} ns p50={} p95={} p99={}",
                samples[50], samples[95], samples[99]
            );
        }
    }
}
