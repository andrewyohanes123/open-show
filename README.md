# OpenShow

Aplikasi presentasi ibadah: lagu, ayat Alkitab, media, dan presentasi, dari jadwal sampai ke layar jemaat. Ditulis dengan Rust dan GPUI Kit.

## Memasang

Unduh dari halaman [Releases](https://github.com/andrewyohanes123/open-show/releases).

- **Windows 10/11 (64-bit)**: jalankan `OpenShow-…-setup.exe`, atau ekstrak `…-windows-x86_64.zip` dan buka `bin\OpenShow.exe`. GStreamer sudah termasuk. Berkasnya tidak ditandatangani, jadi SmartScreen bisa memperingatkan: pilih *More info → Run anyway*.
- **Linux (x86_64, glibc 2.35 atau lebih baru)**: ekstrak `…-linux-x86_64.tar.gz` lalu jalankan `./install.sh`. Aplikasi dipasang ke `~/.local` dan muncul di menu. Untuk mencopotnya: `./install.sh --remove`. Pustaka Anda tidak ikut terhapus.

Saat pertama dijalankan, pustaka awal disalin ke `~/.local/share/openshow/` (Linux) atau `%LOCALAPPDATA%\OpenShow\` (Windows). Isinya Alkitab KJV dan 270 himne domain publik berbahasa Inggris. Untuk memakai folder lain, isi variabel `OPENSHOW_DATA_DIR`.

Program pendukung di Linux (nama paket Arch):

| Paket | Dipakai untuk |
|---|---|
| `gstreamer`, `gst-plugins-base` | Wajib, juga saat membangun aplikasi |
| `gst-plugins-good`, `gst-libav` | Memutar video dan suara (MP4, MKV, H.264, AAC, …) |
| `libreoffice-fresh` | Impor PowerPoint (PDF tidak memerlukannya) |
| `chromium` (atau turunannya) | Tangkapan halaman web |
| `xdg-desktop-portal` dan salah satu backend-nya | Dialog buka dan simpan file |

Tanpa paket untuk video, aplikasi tetap berjalan dan menampilkan paket apa yang kurang.

Di Windows, impor PowerPoint memakai LibreOffice atau, jika tidak ada, Microsoft PowerPoint. Tangkapan halaman web memakai Edge, Chrome, atau Brave.

## Alur kerja

1. **Pustaka** (bawah): pilih tab, cari, klik untuk melihat di Preview. Tombol `+` atau seret untuk memasukkan ke jadwal.
2. **Schedule** (kiri): klik untuk Preview, seret untuk mengubah urutan, klik ganda untuk mengedit salinannya. Mengedit dari jadwal tidak mengubah lagu di pustaka.
3. **Preview → Live**: *Go live* mengirim ke layar. Klik slide mana pun untuk melompat.
4. **Output** menyalakan layar. Peran tiap layar (jemaat, panggung, mati) dan temanya diatur di tab **Screens**.

Jika proyektor terputus saat ibadah, output muncul lagi begitu proyektor tersambung. Jika hanya ada satu layar, output terbuka sebagai jendela biasa.

### Pintasan

Berlaku saat jadwal, preview, atau live yang aktif, bukan saat mengetik di kotak teks.

| Tombol | Fungsi |
|---|---|
| `→` `↓` `Spasi` `PageDown` / `←` `↑` `PageUp` | Slide berikutnya / sebelumnya |
| `Enter` | Go live |
| `Esc` | Layar hitam, tekan lagi untuk kembali |
| `V` lalu angka | Bait ke-n |
| `C`, atau `C` lalu angka | Chorus |
| `B` lalu angka | Bridge |

Di editor lagu: `Ctrl+L` `E` `R` `J` untuk rata kiri, tengah, kanan, dan kiri-kanan; `Ctrl+B` `I` `U`; `Ctrl+Z` / `Ctrl+Y`.

Ruler di atas slide mengatur paragraf yang dipilih: indent kiri, indent kanan, baris pertama, dan tab stop. Tombol `cm` mengganti satuannya ke inci.

## Mengisi pustaka

- **Lagu**: *Import songs* menerima teks biasa, RTF, OpenLyrics, OpenSong, file teks dari akun SongSelect Anda, dan ZIP berisi banyak file seperti itu. Judul bagian (`Verse 1`, `Chorus`, …) dikenali. Lagu yang sudah ada dengan lirik yang sama dilewati.
- **PowerPoint**: *Import files* di tab Presentations menerima PPTX, PPT, ODP, dan PDF.
- **Alkitab**: AYT dan TSI bisa diunduh dari tab Scriptures setelah lisensinya disetujui. TB dan TB2 diisi dari file milik gereja (USFX, USFM, OSIS, atau Zefania; boleh dalam ZIP).
- **Ayat**: ketik rujukan (`yoh 3:16-17`, `john 3:16`) atau beberapa kata dari ayatnya. Pilih versi kedua untuk menampilkan dua terjemahan sekaligus.
- **Laporan CCLI**: *Usage report* mengekspor lagu yang pernah tampil ke CSV, beserta nomor CCLI dan tanggalnya.

## Pindah dari dan ke EasyWorship

**Dari EasyWorship**: ekspor profilnya dengan EasyWorship Profile Transfer Tool, lalu buka file `.ewprofile` lewat *Import songs* di tab Songs. Jadwal (`.ewsx`) dan `Songs.db` dari profil yang masih terpasang juga bisa dibuka. Setelah lagu masuk, OpenShow menawarkan gambar, video, suara, dan PowerPoint yang ikut di dalamnya. File aslinya tidak pernah diubah.

Yang tidak ikut: tema dan format huruf, isi jadwal selain lagu dan media, serta Alkitab. Profil dari EasyWorship 2009 atau lebih lama harus dibuka dulu di versi yang lebih baru.

**Ke EasyWorship**: *Export to EasyWorship* menyimpan semua lagu sebagai `.ewprofile`. Impor file itu dengan Profile Transfer Tool sebagai profil baru, lalu jalankan *Rebuild search keys* di menu Profiles ▸ Utilities supaya pencariannya berfungsi. Format ini disusun dari profil asli EasyWorship 7, tetapi belum dicoba di EasyWorship sendiri, jadi simpan cadangan dulu.

## Sumber data dan lisensi

| Data | Sumber | Lisensi |
|---|---|---|
| King James Version | [eBible.org](https://ebible.org), `eng-kjv2006` | Domain publik. Di Inggris Raya hak cetaknya dipegang Crown |
| Himne | [Open Hymnal Project](http://openhymnal.org) | Domain publik. File yang tidak menyatakannya dengan jelas ditolak saat pustaka dibuat |
| Alkitab Yang Terbuka (AYT) | eBible.org, diunduh pengguna | CC BY-NC |
| Terjemahan Sederhana Indonesia (TSI) | eBible.org, diunduh pengguna | CC BY-SA. Perjanjian Lama belum lengkap |
| Ikon Lucide | dari GPUI Kit | ISC |
| [GStreamer](https://gstreamer.freedesktop.org) dan FFmpeg | hanya di paket Windows, tidak diubah | LGPL; teks lisensinya di folder `licenses` |

**TB dan TB2** adalah hak cipta Lembaga Alkitab Indonesia dan tidak disertakan. Untuk izin, hubungi info@alkitab.or.id.
**Kidung Jemaat dan Nyanyikanlah Kidung Baru** juga tidak disertakan, karena tidak ada lisensi yang mengizinkannya. Impor dari file yang boleh dipakai gereja Anda.

Menampilkan lagu yang masih berhak cipta kepada jemaat memerlukan lisensi, misalnya dari CCLI.

## Batasan

- **SongSelect**: hanya lewat file yang sudah diunduh. Akses langsung memerlukan kerja sama dengan CCLI.
- **Siaran langsung**: tangkap jendela output dengan OBS. NDI tidak ada.
- **Halaman web**: ditampilkan sebagai gambar, tidak interaktif.
- **PowerPoint**: tiap slide menjadi gambar, tanpa animasi.
- **Media**: tidak ada pustaka stok, hanya tiga latar bergerak bawaan.
- **Pemenggalan larik himne** dihitung dari metrum lagunya. Lagu yang metrumnya tidak teratur bisa perlu dirapikan di editor.

## Pengembangan

```sh
cargo run --release
cargo test
cargo clippy --all-targets -- -D warnings

# Membaca profil EasyWorship sungguhan, lalu mengekspor dan membacanya kembali
EASYWORSHIP=profil.ewprofile cargo test --test easyworship -- --ignored --nocapture

# Impor media dan PowerPoint, memerlukan semua program pendukung dan ffmpeg
OPENSHOW_DATA_DIR=$(mktemp -d) cargo test --test media_import -- --ignored

# Membangun ulang pustaka awal dari file USFX KJV dan folder ABC Open Hymnal
cargo run --release --bin seed -- eng-kjv2006_usfx.xml folder-abc/ assets/preset.db
```

Tiap push ke `main` diuji dan dibangun untuk Linux dan Windows oleh GitHub Actions. Untuk merilis, naikkan `version` di `Cargo.toml`, lalu dorong tag dengan nomor yang sama:

```sh
git tag v0.1.0 && git push origin v0.1.0
```
