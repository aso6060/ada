<p align="center"><img src="resources/ada-logo-1024.png" width="110" alt="Ada"></p>
<h1 align="center">Ada</h1>
<p align="center">Windows masaüstün için dinamik ada, dock ve kutular. Rust ile yazıldı. / A dynamic island, a dock and boxes for your Windows desktop. Written in Rust.</p>

<p align="center"><img src="resources/gorseller/masaustu.webp" alt="Ada masaüstünde / Ada on the desktop"></p>

- **Ada:** Müzik, hava durumu, skorlar, ajanda, notlar ve pano geçmişi ekranın üstünde. / Music, weather, scores, agenda, notes and clipboard history at the top of the screen.
- **Dock:** Görev çubuğunun yerine geçer; Başlat menüsü, arama, ses ve Wi-Fi. / Replaces the taskbar, with Start menu, search, sound and Wi-Fi.
- **Kutular / Boxes:** Masaüstü simgelerini taşınabilir, katlanabilir kutularda toplar. / Keeps desktop icons in boxes you can move and collapse.
- **Pencereler ve pano / Windows and clipboard:** Alt+Tab'da canlı önizleme, Win+V'de aranabilir pano. / Live previews on Alt+Tab, a searchable clipboard on Win+V.
- **Güvenli / Safe:** Ada çökse ya da kapatılsa bile görev çubuğu ve simgeler geri gelir. / The taskbar and icons come back even if Ada crashes or is ended.

<table>
<tr><td width="50%" valign="top"><img src="resources/gorseller/medya.webp" alt="Medya / Media"><br><b>Medya / Media</b><br>Çalan şarkıyı gör, durdur, değiştir. / See, pause and skip what is playing.</td><td width="50%" valign="top"><img src="resources/gorseller/spor.webp" alt="Spor / Sports"><br><b>Spor / Sports</b><br>Takımının maçları ve skorları. / Your team's fixtures and scores.</td></tr>
<tr><td width="50%" valign="top"><img src="resources/gorseller/yakala.webp" alt="Yakala / Capture"><br><b>Yakala / Capture</b><br>Ekran görüntüsü, kayıt, metin ve QR okuma, renk seçme. / Screenshots, recording, text and QR reading, color picker.</td><td width="50%" valign="top"><img src="resources/gorseller/gorunum.webp" alt="Görünüm / Appearance"><br><b>Görünüm / Appearance</b><br>Hazır temalar, vurgu rengi, saydamlık. / Themes, accent color, transparency.</td></tr>
</table>

<p align="center"><img src="resources/gorseller/baslat.webp" width="75%" alt="Başlat menüsü / Start menu"><br><b>Başlat menüsü / Start menu</b><br>Yazmaya başla, uygulamayı bul. / Start typing to find an app.</p>

<p align="center"><sub>Görseller örnek verilerle hazırlanmış temsili çizimlerdir. / Images are illustrations made with sample data.</sub></p>

## Kurulum / Install

**Releases** bölümünden `ada.exe` dosyasını indir ve çalıştır. / Download `ada.exe` from **Releases** and run it.

> **Windows uyarısı / Windows warning:** Ada imzalı olmadığı için ilk açılışta "Windows kişisel bilgisayarınızı korudu" uyarısı çıkabilir. **Ek bilgi › Yine de çalıştır** ile açabilirsin. / Ada is not code-signed, so Windows may show "Windows protected your PC" on first launch. Click **More info › Run anyway** to open it.

Dili **Ayarlar › Genel › Dil** bölümünden değiştirebilirsin. / The app starts in Turkish; for English, open **Ayarlar › Genel › Dil › English**.

## Kaynaktan derleme / Build from source

[Rust](https://rustup.rs) (MSVC) ve Visual Studio C++ Build Tools gerekir. / Requires [Rust](https://rustup.rs) (MSVC) and Visual Studio C++ Build Tools.

```powershell
cargo build --release
```

Üçüncü taraf lisansları / Third-party licenses: [THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md)
