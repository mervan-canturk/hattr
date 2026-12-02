# HATTR — Yayla planı

HATTR, [herdr](https://github.com/herdrdev/herdr) (Apache-2.0) üzerine kurulu kişisel bir fork.
İlk büyük özelliği: **Yayla**.

> Yayla: sürünün (herd) mevsime göre taşındığı yer. Her yayla kendi workspace'lerini,
> aktif makinelerini ve ayarlarını taşır; yaylalar arasında tek kısayolla geçilir.

## 1. Kararlar (2026-12-02)

| Konu | Karar |
|---|---|
| Kavram adı | **Yayla** (kodda `yayla`, `Yayla`). "Workspace" ve "space" herdr'da zaten kullanılıyor. |
| Switcher yeri | Sağ dikey şerit (ileride ana pencere tasarımı değişebilir, şerit bağımsız bir bileşen olsun) |
| Makine paylaşımı | Makine tanımı ortak; her yayla makineyi **bağımsız** aktif eder |
| Ayrışan şeyler | Agent listesi/bildirimler, varsayılan dizin/shell, env, tema/renk |
| Ayar modeli | **Global ayar + yayla bazlı override** (yayla bir alanı yazmazsa global değer geçer) |
| Upstream ilişkisi | Soft fork: `upstream/master` düzenli rebase. Upstream'e PR/issue açılmaz. |
| Geliştirme ortamı | Native macOS (Docker yok, gerekçe §3) |

## 2. Mimari özet (kod okumasından)

- `Workspace` → `Tab` → `Pane`. Workspace'ler **sunucu** tarafında (`AppState`, `src/app/state.rs`).
- Kayıtlı SSH makineleri **client** tarafında: `EndpointCatalog` (`src/client/endpoint/catalog.rs`),
  dosya `$XDG_STATE_HOME/herdr/client/endpoints.json`. Aktiflik tek bir global `enabled` bayrağı.
- Bağlantıları `EndpointSupervisors::reconcile_profiles` (`src/client/endpoint/supervisor.rs`) açar/kapatır.
- Sidebar/agent listesi tamamen client: `src/client/shell/{sidebar,endpoint_sidebar,agent_sidebar}.rs`.
- AGENTS.md kuralı: sunum durumu TUI/client'ta kalır, sunucu protokolü (frozen codec'ler) bozulmaz.

**Sonuç: Yayla tamamen client tarafında bir katman.** Sunucuya ve wire protokolüne dokunmadan
yapılabilir. Bu hem upstream rebase'lerini kolaylaştırır hem de uzak makinelerde
standart herdr sunucusu çalışmaya devam edebilir.

## 3. Ortam

- Donanım: Apple M3 Pro, 11 çekirdek, 18 GB RAM, 188 GB boş disk. Yeterli.
- Kurulu/kurulan: rustup (toolchain `1.96.1` `rust-toolchain.toml`'dan otomatik), `just`,
  zig `0.16.0` (`~/.local/zig/zig-aarch64-macos-0.16.0`, build için `ZIG=` env ile).
- **Docker neden yok:** herdr bir TUI + PTY + macOS süreç denetimi uygulaması. Gerçek terminalde,
  gerçek SSH makinelerine karşı test edilmesi gerekiyor. Container bunu zorlaştırır, bir şey kazandırmaz.
  Linux derleme kontrolü gerekirse ileride tek seferlik bir Docker job eklenebilir.
- Çalışan herdr ile çakışmamak için HATTR ayrı veri dizini kullanmalı (Faz 0).

## 4. Fazlar

Her faz sonunda: `just lint`, `just test` yeşil + elle deneme. Her faz ayrı commit/branch.

### Faz 0 — Fork hijyeni (~1 oturum)
1. Cargo binary `herdr` kalır (testler bu ada bağlı); `just install-hattr` onu `~/.local/bin/hattr` olarak kurar. ✅
2. Config/state/socket dizinleri `hattr` (`app_dir_name()`, `src/config/io.rs`). ✅
   Yüklü herdr ile yan yana çalışabilmeli.
3. **Auto-update kapalı** (`src/update.rs`, `HATTR_UPDATE_DISABLED`). ✅ Agent detection manifest güncellemeleri açık kalır. Yoksa upstream herdr binary'si hattr'ın üstüne yazılır.
4. ✅ `just upstream-sync` tarifi: `git fetch upstream && git rebase upstream/master`.
5. ✅ README'ye fork notu.
6. Sonra: detach sonrası "`herdr` ile bağlan" ipucu metinleri `hattr` demeli (`session::local_attach_command`).

### Faz 1 — Yayla veri modeli (~1 oturum) ✅ `src/client/yayla.rs`, 10 test
- `src/client/yayla/` modülü, dosya `state_dir()/client/yaylas.json`, `version` alanlı.
- `Yayla { id, label, short (2 harf), color, active_profiles: Vec<ProfileId>, local_enabled: bool,
  workspace_ids: HashMap<EndpointId, Vec<WorkspaceId>>, overrides: YaylaOverrides }`
- `current_yayla`, ilk açılışta mevcut her şeyi kapsayan bir "Varsayılan" yayla oluşturulur (migrasyon).
- Saf veri + birim testleri. UI yok.

### Faz 2 — Filtreleme (~1-2 oturum)
- `reconcile_profiles`'a `enabled ∩ yayla.active_profiles` geçir. Katalog şemasına dokunma
  (`deny_unknown_fields`).
- Aynı makine iki yaylada: bağlantı yayla başına bağımsız (karar §1). İlk sürümde sadece aktif
  yaylanın bağlantıları açık. Arka plan yaylalarının bağlantıları **açık kalır** (karar 2026-12-02).
- Sidebar, endpoint grupları, agent listesi ve workspace gezinmesi aktif yaylaya göre filtrelenir.
- Aktif yaylada açılan yeni workspace otomatik o yaylaya eklenir.

### Faz 3 — Switcher + kısayollar (~1 oturum)
- Sağ kenarda dikey şerit: kısa etiket + renk, aktif olan vurgulu, `+` ile yeni yayla. Mouse tıklaması (`ShellHitMap`).
- Kısayollar: `next_yayla`, `previous_yayla`, `prefix+1..9` ile doğrudan seçim, yayla seçici (picker).
- Diğer yaylada bekleyen agent varsa şeritte rozet.

### Faz 4 — Yayla bazlı ayarlar (~1-2 oturum)
- `config.toml`: global ayar aynen kalır, `[yayla.<id>]` tabloları override eder (cwd, shell, env, theme accent).
- Pane açılırken env/cwd/shell yayla override'ından gelir.
- Yayla yönetim ekranı (yeniden adlandır, renk, makine ata, sil), mevcut modal dili ile.

### Faz 6 — Tünel: makine başına gömülü WireGuard (~4-6 oturum, Yayla'dan sonra)
Amaç: sistem VPN'i açmadan, sadece o makinenin SSH trafiği WireGuard'dan geçsin.
- herdr sistem `ssh`'ını çağırıyor ve kendi ssh config'ini yazıyor (`src/remote/attach.rs` `write_managed_ssh_config`).
  Tünel buraya `ProxyCommand <hattr> wg-proxy <machine> %h %p` olarak girer, SSH kodu değişmez.
- Motor: boringtun `noise::Tunn` (BSD-3) + smoltcp (0BSD), root/TUN gerektirmez. Yedek: Mullvad GotaTun (MPL-2.0).
- `hattr tunnel import file.conf` standart wg-quick formatı; private key macOS Keychain'de.
- **Anahtar başına tek tünel**: profil başına bir daemon, birden çok makine aynı tüneli paylaşır.
- **Ayrı WireGuard peer şart**: sistem VPN'iyle aynı key kullanılırsa iki oturum birbirini düşürür.
- Managed ssh config yazılamazsa tünelli makinede direkt bağlantıya düşmek YASAK (hard error).
- Riskler: smoltcp TCP ayarı (MTU ~1420), tünel içi DNS (hedef IP önerilir), ConnectTimeout vs daemon soğuk başlangıç.
- iPad/iPhone: kapsam dışı. Gerçekçi yol: WireGuard app + AllowedIPs sadece sunucu subnet'leri (split tunnel) + SSH app.

### Faz 7 — Misafir erişimi (~1-2 oturum MVP)
- `hattr guest invite --pane <id> --mode view|interactive --ttl 2h`
- Sunucuda yeni OS kullanıcısı yok: host kullanıcısının `authorized_keys`'ine
  `restrict,pty,expiry-time=...,command="hattr guest-serve <grant>"` satırı. Revoke = satırı sil + canlı oturumu öldür.
- Misafir tek dosyalık bundle alır (key, known_hosts, host, komut); sadece `ssh -t` yeter.
- Faz 6 ile: bundle sadece sshd portuna izinli kısıtlı bir WireGuard peer de taşıyabilir.
- Uyarı: interactive + shell çalışan pane = sizin kullanıcınızla tam shell. Varsayılan view-only.
- Workspace kapsamlı tam-UI misafir (sunucu tarafı yetki) sonraki iş: büyük, upstream'e çok dokunur, ayrı güvenlik incelemesi.

### Faz 5 — Cila (sonra)
- CLI: `hattr yayla list|switch|new`.
- Yaylalar arası workspace taşıma (sürükle/komut).
- Ana pencere yeniden tasarımı (senin "ana windows" planın): ayrı bir plan.

## 4b. Mobil uygulamalar ve upstream repo haritası (not, 2026-12-02)
Kullanıcı notu: **mobil uygulamalar (iOS/iPadOS/Android) yol haritasında olacak.**
herdrdev org'undaki repolar (hepsi Apache-2.0):
- `herdr`: bu TUI, forkumuzun tabanı.
- `herdr-core` (`hc`): hiçbir şey çizmeyen headless çekirdek, shell/agent/uygulamalardan kullanılır.
- `herdr-app`: masaüstü uygulaması (Rust, GPU/Vulkan). "Spaces" kavramı var, Yayla ile örtüşebilir.
- `herdr-layout-examples`, `herdr-nix`: yardımcı.
Mobil uygulama kaynağı bu repolarda görünmüyor. Upstream core + app ayrımına gidiyor:
mobil HATTR muhtemelen `herdr-core`'a bağlanan ayrı bir istemci olur. Ayrı araştırma: core API'si,
herdr-app "spaces" modeli ve TUI'nin core'a geçiş takvimi (forkun tabanını etkileyebilir).

## 5. Açık sorular
1. ~~Arka plan yayla bağlantıları~~ → **Karar: açık kalır** (bildirim + şeritte rozet).
2. Bir workspace aynı anda iki yaylada görünebilsin mi?
3. Yayla tanımları makineler arası senkron olsun mu (ör. dotfiles repo), yoksa sadece bu Mac mi?

## 6. Model kullanımı
- Planlama/mimari kararları ve zor refactor'lar: Fable 5.2 (daha derin akıl yürütme).
- Fazların mekanik uygulaması, test yazımı: Opus 5.5.
- Geçiş: `/model` komutu.
