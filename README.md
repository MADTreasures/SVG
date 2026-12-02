# Vectorise – Bild → SVG für Android

Vectorise wandelt jedes Bild (PNG, JPEG, WebP …) direkt auf dem Gerät in ein sauberes
SVG um: **Flächen mit glatten Bézier-Kurven statt Pixel**, beliebig skalierbar.
Es wird nichts hochgeladen; die App braucht keine Berechtigungen und kein Internet.

Ausgelegt auf aktuelle 64-Bit-ARM-Geräte wie den Snapdragon 8 Elite Gen 5: Die
Rechenarbeit erledigt eine native Rust-Engine (arm64-v8a, 16-KB-Seiten), die alle
CPU-Kerne nutzt.

## Funktionen

- Bild aus Galerie oder Dateien wählen – oder aus einer anderen App mit Vectorise **teilen**
- Vorher/Nachher-Ansicht mit Schieberegler, Zoom (Pinch, Doppeltipp) bis in die Kurven
- Vorgaben: Illustration, Foto, Logo/Grafik, Maximales Detail
- Regler: Detailgrad, Kurvenglättung, Rauschfilter, Arbeitsauflösung
- Farbverläufe (lineare Gradienten) für schattierte Flächen
- Transparenz bleibt erhalten
- Kleine Bilder werden intern bis 2× vergrössert, damit die Kurven glatter werden
- SVG **speichern** oder **teilen**; das SVG behält die Pixelmasse des Originals als `viewBox`

## So arbeitet die Engine (`engine/`)

1. **Farbraum** – Umrechnung nach Oklab (wahrnehmungsnah), optional kantenerhaltender Rauschfilter.
2. **Kanten** – Anti-Aliasing- und Unschärfe-Pixel werden erkannt und der passenden Seite
   zugeschlagen; die Flächen treffen sich in der Mitte der Kante.
3. **Segmentierung** – gieriges Zusammenfassen von Regionen nach einem
   Mumford-Shah-Kriterium (stückweise konstante oder lineare Farbmodelle). Ein einziger
   Massstab (*Detailgrad*) entscheidet, was als eigene Fläche erhalten bleibt.
4. **Topologie** – Grenzen werden als *gemeinsame* Kantenzüge zwischen Knotenpunkten
   verfolgt. Zwei Nachbarflächen benutzen exakt dieselbe Kurve: keine Lücken, keine Überlappungen.
5. **Kurven** – Subpixel-genaue Kantenlage aus den Anti-Aliasing-Werten, Ecken werden als
   scharfe Punkte rekonstruiert, dazwischen kubische Béziers (Schneider-Fit) bzw. echte Geraden.
6. **SVG** – kompakte relative Pfade, Flächen gestapelt (oder mit Löchern), darunter eine
   „Fugenfüller“-Ebene (`<g id="gap">`), die die bekannten Haarlinien zwischen
   aneinanderstossenden Flächen in allen Viewern verhindert. Wer sie nicht braucht,
   kann die Gruppe einfach löschen.

Richtwerte (4 Kerne, Desktop): 2500 × 2500 px in ca. 1,5 s, 3500 × 3500 px in ca. 2,7 s,
5000 × 5000 px in ca. 5 s.

## Bauen

Voraussetzungen: JDK 17+, Android SDK (Plattform 36) mit NDK `28.2.13676358`,
Rust (stable) mit `rustup target add aarch64-linux-android` und `cargo install cargo-ndk`.

```sh
./gradlew :app:assembleRelease        # APK: app/build/outputs/apk/release/app-release.apk
./gradlew :app:testDebugUnitTest      # JNI-Brücke gegen die Host-Version der Engine
cd engine && cargo test --release     # Engine-Tests
```

Gradle ruft `cargo ndk` selbst auf (Task `cargoNdkBuild`). Jeder Push baut die APK
ausserdem über GitHub Actions (Artefakt `vectorise-apk`).

Kommandozeile zum Ausprobieren am Rechner:

```sh
cd engine
cargo run --release --features cli -- bild.png bild.svg --detail 0.7 --max-side 3500
```

### Signatur

`app/sideload.keystore` ist ein **öffentlicher** Schlüssel nur für selbst installierte
Builds: So lässt sich jede neue APK über die alte installieren, egal wo sie gebaut wurde.
Für eine Veröffentlichung im Store einen eigenen Schlüssel über die Umgebungsvariablen
`VEKTOR_KEYSTORE`, `VEKTOR_KEYSTORE_PASSWORD`, `VEKTOR_KEY_ALIAS`, `VEKTOR_KEY_PASSWORD` setzen.

## Aufbau

| Pfad | Inhalt |
| --- | --- |
| `engine/` | Rust: Vektorisierung, CLI, JNI-Brücke |
| `app/` | Android-App (Kotlin, Jetpack Compose) |
| `app/src/main/assets/viewer/` | Vorher/Nachher-Ansicht (läuft im System-WebView) |
