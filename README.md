# vCity – Altstadtbrücke

Um 07:30 Uhr hat der Bus der Linie 42 Grün. Trotzdem sitzen 47 Menschen fest. Die Schlange der Linksabbieger reicht in die gemeinsame Zufahrt zurück. Wie viele Menschen bringst du bis 08:00 Uhr ans Ziel?

**Meilenstein 1** ist ein eigenständig spielbares Szenario für macOS auf Apple Silicon. Der Prototyp simuliert einzelne Autos und Busse an einer Kreuzung. Fahrten und Besetzung stammen aus einem festen, synthetischen Datensatz. Stadtwachstum, ein stadtweites Straßennetz und die Verwaltung des Busbetriebs folgen in späteren Meilensteinen.

## Erste Runde

1. Starte `vCity.app`. Die Zeit läuft mit dreifacher Geschwindigkeit. Mit der Leertaste kannst du pausieren.
2. Zieh den gelben Griff an der Abbiegespur Richtung Bus. Jede Verlängerung um sechs Meter kostet 3.000 €. Du hast 12.000 € und kannst die Spur von 42 auf 66 Meter verlängern.
3. Verändere rechts die **Grünzeit** der Linksabbieger. Jede zusätzliche Sekunde fehlt dem Querverkehr. Vergleiche die erwarteten Ankünfte insgesamt, in der Linie 42 und im Querverkehr.
4. Wähle **Änderung übernehmen**. Die Ampel wechselt zum nächsten Umlauf auf die neue Schaltung. Bei einer Verlängerung wird der betroffene Abschnitt erst geräumt und anschließend zwölf Spielsekunden lang neu markiert. Gezahlte Verlängerungen bleiben bis zum Neustart bestehen.
5. Mit **4** läuft die Zeit 30-mal so schnell. Um 08:00 Uhr siehst du die Bilanz gegenüber demselben Morgen ohne Eingriff. Mit **R** kannst du eine andere Lösung unter identischen Bedingungen ausprobieren.

Die Vorschau berechnet in einem Hintergrundthread zwei Varianten ab dem angezeigten Zeitpunkt. Eine übernimmt deinen Entwurf, die andere behält die bisherigen Einstellungen. Die Stadt läuft dabei weiter. Übernimmst du den Entwurf später, kann sich das Ergebnis ändern. Erst beim Übernehmen wird der Betrag abgezogen.

## Bedienung

| Aktion | Maus, Trackpad oder Tastatur |
|---|---|
| Spurlänge ändern | Gelber Griff, Plus/Minus oder ← / → |
| Grünzeit ändern | Plus/Minus oder ↓ / ↑ |
| Entwurf übernehmen oder verwerfen | Eingabetaste oder Esc |
| Karte verschieben | Mit der linken Maustaste ziehen |
| Kamera drehen und neigen | Mit der rechten Maustaste ziehen, zum Drehen auch Q / E |
| Zoomen | Scrollen oder zwei Finger zusammen- bzw. auseinanderziehen |
| Kreuzung von oben ansehen | Kreuzung anklicken oder T drücken |
| Kamera zentrieren | H |
| Pause oder weiter | Leertaste |
| Tempo 1×, 3×, 10×, 30× | 1, 2, 3, 4 |
| Vollbild | F oder F11 |
| Morgen neu starten | R |
| Hilfe anzeigen | Fragezeichen neben „Neustart“ |

## Bauen und prüfen

Vorausgesetzt sind ein Apple-Silicon-Mac mit Metal, Xcode Command Line Tools und Rust über rustup. Die Toolchain steht in [rust-toolchain.toml](rust-toolchain.toml). Im Projektordner baut der folgende Befehl [die lokale Mac-App](target/vCity.app) mit Symbol, Szenendaten und Ad-hoc-Signatur.

```sh
cargo run --locked -p xtask -- macos
```

Die App ist lokal signiert und nicht notarisiert. Vor dem Start mit `pgrep -ix vcity` prüfen, ob schon eine Sitzung läuft. Das Spiel hält pro Benutzer eine Dateisperre unter `~/Library/Application Support/de.vcity.game/`. Bei einem erneuten Start fordert es macOS auf, die vorhandene App zu aktivieren. Der Sperrstatus erlischt mit dem Prozess. Bei der Entwicklung lässt sich das Spiel auch mit `cargo run --locked --release -p vcity` starten.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --locked --all-targets -- -D warnings
cargo test --workspace --locked
cargo test --workspace --locked --release
VCITY_SCREENSHOT="$PWD/target/Altstadtbruecke.png" cargo test --locked --bin vcity render_complete_scene
```

Der letzte Test rendert die Szene mit 12 Sekunden Grün und 60 Metern Spur als Entwurf in eine Metal-Textur. Er benötigt kein Spielfenster. Für Messungen an einem einzelnen regulären Start protokolliert `VCITY_PROFILE=1` nach 60 Aufwärmbildern die Zeit zwischen 300 weiteren Zeichenaufrufen. Diese Werte messen den Aufruftakt der Spielschleife, die reine GPU-Zeit und die tatsächlichen Präsentationszeitpunkte am Display sind darin nicht separat erfasst.

Läuft das App-Paket bereits, kann ein separater Test die Erkennung der vorhandenen Sitzung überprüfen. Er öffnet kein Fenster und verändert den Spielstand nicht.

```sh
VCITY_RUNNING_PID="$(pgrep -ix vcity)" cargo test --locked --bin vcity detects_an_existing_bundle -- --ignored
```

## Aufbau

- [sim](sim/src/lib.rs) berechnet die Bewegungen in Schritten von 0,1 Sekunden. Als angekommen zählt die Besetzung, sobald das Fahrzeug das Ende seiner simulierten Route erreicht. Auch Wartende zählen weiterhin zu den Menschen, die ihr Ziel noch erreichen müssen.
- [scenery](scenery/src/lib.rs) erzeugt die Modellstadt aus Vorlagen. [assets](assets) enthält Stadtbild, Verkehrsaufkommen, Fahrzeuge, Straßenprofil, Kamera und Layout.
- [src](src) koordiniert Sitzung, Vorschau, Eingaben, eigene WGSL-Shader und die Oberfläche. Die Stadt und das egui-Overlay verwenden gemeinsam wgpu 31.0.1 über Metal.
- [xtask](xtask/src/main.rs) erstellt das App-Paket. Die Versionsnummer stammt aus [Cargo.toml](Cargo.toml).

## Abhängigkeiten

Die direkten Abhängigkeiten sind auf stabile Versionen abgestimmt. [Cargo.lock](Cargo.lock) hält die aufgelösten Versionen fest. Die folgenden älteren Versionen bleiben durch die Versionsvorgaben indirekter Abhängigkeiten parallel im macOS-Build. Mit `cargo tree -d --locked --depth 1` lassen sich die Verursacher prüfen.

| Quelle | Ältere Version | Parallele Version |
|---|---|---|
| winit über Core Graphics | bitflags 1.3.2 | 2.13.4 |
| winit | block2 0.5.1 | 0.6.2 |
| winit | objc2 0.5.3 | 0.6.5 |
| winit | objc2-app-kit 0.2.2 | 0.3.2 |
| winit | objc2-foundation 0.2.2 | 0.3.2 |
| zerocopy-derive | syn 2.0.119 | 3.0.14 |
| png, nur für Tests | miniz_oxide 0.8.9 | 0.9.1 |

## Lizenz

[AGPL-3.0-or-later](LICENSE)
