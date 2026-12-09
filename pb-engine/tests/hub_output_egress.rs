//! Hub broker Output egress through the real MQTT pack: the synthetic hub client must
//! connect on its own when the embedded broker starts (UI said auto_connect=false), and a
//! value sent before it connected must still be published (replayed on connect).
//! Skips when the pack library or `mosquitto_sub` is not available.

use pb_engine::{EngineCommand, EngineHandle, EngineId, EngineOptions};
use pb_points::{PointValue, Quality};
use std::process::Command;
use std::time::Duration;

#[test]
fn hub_client_follows_broker_and_replays_values() {
    let lib = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/debug/libpb_mqtt.so");
    if !lib.exists() || Command::new("mosquitto_sub").arg("--help").output().is_err() {
        eprintln!("skip: needs target/debug/libpb_mqtt.so and mosquitto_sub");
        return;
    }
    let dir = std::env::temp_dir().join(format!("pb-hub-egress-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::copy(&lib, dir.join("libpb_mqtt.so")).unwrap();
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();

    let host = EngineHandle::spawn_with(EngineOptions { modules_dir: Some(dir.clone()), points: None });
    let pts = host.points();
    // Static value present before anything connects (a coil that never changes).
    pts.lock().unwrap().upsert("modbus_2", PointValue::F64(44.8), Quality::Good, "modbus/x::holding:2:f32");
    let cfg = serde_json::json!({"clients":[
        {"role":"broker","auto_start":true,"bind":"127.0.0.1","port":port,"anonymous":true},
        {"id":"hub","host":"127.0.0.1","port":port,"client_id":"pb-embed-hub",
         "auto_connect":false,"follow_embedded":true,
         "outputs":[{"point":"modbus_1","topic":"t/m1","retain":false},
                    {"point":"modbus_2","topic":"t/m2","retain":true}]}]});
    host.submit(EngineId::Mqtt, EngineCommand::Configure { json: cfg.to_string() });

    let writer_pts = pts.clone();
    let writer = std::thread::spawn(move || {
        for i in 0..50 {
            writer_pts.lock().unwrap().upsert("modbus_1", PointValue::F64(i as f64), Quality::Good, "modbus/x::holding:0:f32");
            std::thread::sleep(Duration::from_millis(100));
        }
    });
    std::thread::sleep(Duration::from_millis(2500));
    let out = Command::new("mosquitto_sub")
        .args(["-h", "127.0.0.1", "-p", &port.to_string(), "-t", "t/#", "-v", "-W", "2"])
        .output()
        .unwrap();
    writer.join().unwrap();
    let got = String::from_utf8_lossy(&out.stdout).to_string();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(got.contains("t/m2 44.8"), "static retained value missing: {got}");
    let live = got.lines().filter(|l| l.starts_with("t/m1 ")).count();
    assert!(live >= 5, "live updates missing ({live}): {got}");
}
