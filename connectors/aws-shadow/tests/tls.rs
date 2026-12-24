//! Mutual TLS, as AWS IoT needs it: the connector and the stand-in reach a Mosquitto broker
//! whose listener takes only clients with a certificate of the test's CA, and a report and a
//! set go through. It needs Docker, so it is ignored by default; scripts/check.sh runs it
//! when Docker is running and in CI. The certificates are made for the test.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use iof_aws_shadow_connector::document::{self, Key};
use iof_aws_shadow_connector::shadow::Shadow;
use iof_aws_shadow_connector::stand_in::{self, Service};
use iof_aws_shadow_connector::{Broker, Documents, Tls, device_fields, serve};
use iof_mqtt_connector::{ConnectorKey, DeviceFields, IofUrl, Settings};
use rcgen::{BasicConstraints, CertificateParams, CertifiedIssuer, DnType, IsCa, KeyPair};
use rumqttc::{AsyncClient, Event, MqttOptions, Packet, QoS, SubscribeFilter};

use iof_mqtt_connector::test_support as common;

use common::FakeIof;

const LIMIT: Duration = Duration::from_secs(10);

/// A CA, and certificates it signed for the broker and for a client, as PEM files in a
/// folder of their own.
struct Certificates {
    dir: PathBuf,
}

impl Certificates {
    fn make() -> Certificates {
        let dir = std::env::temp_dir().join(format!(
            "iof-aws-shadow-tls-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let ca = new_ca("test CA");
        write(&dir, "ca.pem", &ca.pem());
        for (name, names) in [("broker", vec!["localhost".to_owned()]), ("client", vec![])] {
            let key = KeyPair::generate().unwrap();
            let cert = params(name, names).signed_by(&key, &ca).unwrap();
            write(&dir, &format!("{name}.pem"), &cert.pem());
            write(&dir, &format!("{name}-key.pem"), &key.serialize_pem());
        }
        let other = new_ca("another CA");
        let key = KeyPair::generate().unwrap();
        let cert = params("stranger", vec![]).signed_by(&key, &other).unwrap();
        write(&dir, "stranger.pem", &cert.pem());
        write(&dir, "stranger-key.pem", &key.serialize_pem());
        Certificates { dir }
    }

    fn tls(&self, client: &str) -> Tls {
        Tls::from_files(
            &self.dir.join("ca.pem"),
            &self.dir.join(format!("{client}.pem")),
            &self.dir.join(format!("{client}-key.pem")),
        )
        .unwrap()
    }
}

impl Drop for Certificates {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// A certificate's parameters, with a name of its own: one with its issuer's name would be
/// taken for one that signed itself.
fn params(name: &str, names: Vec<String>) -> CertificateParams {
    let mut params = CertificateParams::new(names).unwrap();
    params.distinguished_name.push(DnType::CommonName, name);
    params
}

fn new_ca(name: &str) -> CertifiedIssuer<'static, KeyPair> {
    let mut params = params(name, vec![]);
    params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    CertifiedIssuer::self_signed(params, KeyPair::generate().unwrap()).unwrap()
}

/// Readable by the broker's own user in its container; the files are the test's alone.
fn write(dir: &Path, name: &str, text: &str) {
    std::fs::write(dir.join(name), text).unwrap();
}

/// Mosquitto with one TLS listener that requires a client certificate of the test's CA,
/// removed when dropped.
struct TlsBroker {
    container: String,
    port: u16,
}

impl TlsBroker {
    fn start(certificates: &Certificates) -> TlsBroker {
        write(
            &certificates.dir,
            "mosquitto.conf",
            "listener 8883\nallow_anonymous true\nrequire_certificate true\n\
             cafile /iof/ca.pem\ncertfile /iof/broker.pem\nkeyfile /iof/broker-key.pem\n",
        );
        let output = Command::new("docker")
            .args([
                "run",
                "--detach",
                "--rm",
                "--publish",
                "127.0.0.1::8883",
                "--volume",
            ])
            .arg(format!("{}:/iof:ro", certificates.dir.display()))
            .arg(common::MOSQUITTO)
            .args(["mosquitto", "-c", "/iof/mosquitto.conf"])
            .output()
            .expect("cannot run docker");
        assert!(
            output.status.success(),
            "cannot start Mosquitto: {output:?}"
        );
        let container = String::from_utf8(output.stdout).unwrap().trim().to_owned();
        let output = Command::new("docker")
            .args(["port", &container, "8883/tcp"])
            .output()
            .unwrap();
        let address = String::from_utf8(output.stdout).unwrap();
        let port = address
            .lines()
            .next()
            .unwrap()
            .rsplit_once(':')
            .unwrap()
            .1
            .parse()
            .unwrap();
        TlsBroker { container, port }
    }

    fn broker(&self, client_id: &str, tls: Tls) -> Broker {
        Broker {
            host: "localhost".to_owned(),
            port: self.port,
            client_id: client_id.to_owned(),
            keep_alive: Duration::from_secs(30),
            tls: Some(tls),
        }
    }

    /// A client presenting `tls`, and its first event from the broker that is not an
    /// outgoing packet. With `until_up`, it connects again after a failed connection until
    /// the listener is up: Docker takes a connection before the broker listens, and drops it.
    async fn first_event(&self, tls: &Tls, until_up: bool) -> Result<Packet, String> {
        let deadline = tokio::time::Instant::now() + LIMIT;
        loop {
            let mut options = MqttOptions::new("probe", "localhost", self.port);
            options.set_transport(tls.transport());
            let (_client, mut events) = AsyncClient::new(options, 4);
            match events.poll().await {
                Ok(Event::Incoming(packet)) => return Ok(packet),
                Ok(Event::Outgoing(_)) => continue,
                Err(_) if until_up && tokio::time::Instant::now() < deadline => {
                    // pause: Docker does not say when the broker listens.
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
                Err(error) => return Err(error.to_string()),
            }
        }
    }
}

impl Drop for TlsBroker {
    fn drop(&mut self) {
        let _ = Command::new("docker")
            .args(["rm", "--force", &self.container])
            .output();
    }
}

#[tokio::test]
#[ignore = "needs Docker"]
async fn the_connector_reaches_a_broker_that_requires_its_certificate() {
    let certificates = Certificates::make();
    let mosquitto = TlsBroker::start(&certificates);
    // The listener refuses a client whose certificate another CA signed, so a client that
    // gets through presented the test CA's.
    let probe = mosquitto
        .first_event(&certificates.tls("client"), true)
        .await;
    assert!(matches!(probe, Ok(Packet::ConnAck(_))), "{probe:?}");
    let stranger = mosquitto
        .first_event(&certificates.tls("stranger"), false)
        .await;
    assert!(stranger.is_err(), "{stranger:?}");

    let shadow = Shadow::named("iof").unwrap();
    let key = Key::new("iof").unwrap();
    let iof = FakeIof::start(vec![Some((200, r#"{"flag_set":"AQID"}"#))]).await;
    let mut service = stand_in::serve(
        mosquitto.broker("stand-in", certificates.tls("client")),
        Service {
            only: None,
            max_document_bytes: None,
        },
    );
    tokio::time::timeout(LIMIT, service.subscribed())
        .await
        .unwrap();
    let mut server = serve(
        mosquitto.broker("connector", certificates.tls("client")),
        Documents {
            shadow: shadow.clone(),
            key: key.clone(),
            max_document_bytes: 8192,
        },
        Settings {
            iof_url: IofUrl::new(&iof.url).unwrap(),
            connector_key: ConnectorKey::new(common::KEY).unwrap(),
            retry: Duration::from_millis(100),
            retry_max: Duration::from_millis(400),
            timeout: Duration::from_secs(5),
            fields: DeviceFields::new(device_fields),
        },
    );
    tokio::time::timeout(LIMIT, server.subscribed())
        .await
        .unwrap();

    let mut options = MqttOptions::new("device-a", "localhost", mosquitto.port);
    options.set_transport(certificates.tls("client").transport());
    let (device, mut events) = AsyncClient::new(options, 16);
    device
        .subscribe_many([SubscribeFilter::new(
            shadow.topic("a", "update/delta"),
            QoS::AtLeastOnce,
        )])
        .await
        .unwrap();
    let delta = tokio::time::timeout(LIMIT, async {
        loop {
            match events.poll().await.unwrap() {
                Event::Incoming(Packet::SubAck(_)) => device
                    .publish(
                        shadow.topic("a", "update"),
                        QoS::AtLeastOnce,
                        false,
                        document::reported(&key, Some(&[7]), "a-1"),
                    )
                    .await
                    .unwrap(),
                Event::Incoming(Packet::Publish(publish)) => {
                    return document::delta(&publish.payload, &key).unwrap();
                }
                _ => {}
            }
        }
    })
    .await
    .expect("the device got no delta");
    assert_eq!(delta, Some(Some(vec![1, 2, 3])));
    server.stop().await;
    service.stop().await;
    assert_eq!(iof.bodies(), [r#"{"report":"Bw=="}"#]);
}
