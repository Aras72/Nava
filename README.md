<p align="center">
  <img src="assets/icon.png" width="112" alt="Nava">
</p>

<h1 align="center">Nava (نوا)</h1>

<p align="center">دیکتهٔ صوتی آفلاین برای ویندوز — فارسی، انگلیسی، ترکی و تشخیص خودکار زبان.<br>یک فایل اجرایی، بدون نصب‌کننده، بدون نیاز به دسترسی Administrator.</p>

---

## ویژگی‌ها

- **کاملاً آفلاین** — تشخیص گفتار روی همان دستگاه انجام می‌شود: فارسی، انگلیسی، ترکی و حالت‌های خودکار `Auto (EN/FA)` و `Auto (EN/FA/TR)` (تشخیص خودکار زبان با `tinylid`).
- **ترجمهٔ مستقیم گفتار (Speak-to-Translate)** — با نگه‌داشتن کلید جدا (`Left Ctrl + Left Alt` به‌صورت پیش‌فرض؛ یا `Left Ctrl + Left Shift`، `F9`، `Off`) حرف بزن و رها کن تا متن به زبان مقصد (`Turkish` / `English` / `Persian`) ترجمه شود و مستقیم پیست شود. دیکتهٔ معمولی همچنان ۱۰۰٪ آفلاین و بی‌تغییر است؛ ترجمه فقط متن را (نه صدا را) و فقط وقتی این کلید را نگه داری به سرویس ترجمه می‌فرستد. اگر اینترنت نباشد، متن اصلی روی کلیپ‌بورد می‌ماند و چیزی اشتباه پیست نمی‌شود.
- **تک‌فایل و قابل حمل** — فقط `Nava.exe`؛ نه نصب‌کننده، نه پایتون، نه runtime جدا.
- **نگه دار، حرف بزن، رها کن** — کلید پیش‌فرض `Alt` چپ است و قابل تغییر به `Alt` راست، `Ctrl+Space` یا `F8`. ترکیب‌های ویندوز مثل `Alt+Tab` و `Alt+F4` دست‌نخورده می‌مانند.
- **پیست خودکار** — متن در همان کادری که مکان‌نماست پیست می‌شود؛ `Ctrl+Shift+V` همیشه آخرین متن را دوباره پیست می‌کند. برای Remote Desktop حدود ۱۰۰ میلی‌ثانیه صبر می‌شود تا Clipboard Redirection همگام شود.
- **انتخاب میکروفون** — از `System default` یا هر دستگاه ورودی متصل؛ نام کامل هدست‌های Bluetooth (Hands-Free / HFP) نمایش داده می‌شود. اگر هدستِ ذخیره‌شده قطع باشد، بی‌صدا به `System default` برمی‌گردد.
- **Start with Windows** — سوییچ روشن/خاموش برای اجرای خودکار با ورود به ویندوز؛ در سینی سیستم و بی‌صدا.
- **تاریخچهٔ ۵ روزه** — رونویسی‌های اخیر با زمان، برچسب زبان (`FA` / `EN` / `TR` و برچسب ترجمه مثل `FA→TR`) و دکمهٔ `Copy`؛ پاک‌کردن دستی با `Clear history`. موارد قدیمی‌تر از ۵ روز خودکار حذف می‌شوند.
- **Check for updates** — بررسی نسخهٔ جدید از GitHub Releases و بازکردن صفحهٔ انتشار در مرورگر پیش‌فرض.

## دانلود و شروع سریع

۱. از بخش Releases فایل `Nava.exe` را دانلود کن:

https://github.com/Aras72/Nava/releases/latest

۲. فایل را در هر پوشه‌ای بگذار و دوبار کلیک کن. نصب‌کننده ندارد و دسترسی Administrator لازم نیست.
اگر بار اول SmartScreen پیام داد: More info → Run anyway.

۳. بار اول، سه فایل مدل اصلی (حدود ۳۶ مگابایت) از مخزن رسمی `TelegramMessenger/TinyASR` در HuggingFace دانلود
و در این مسیر ذخیره می‌شوند:

```
%APPDATA%\Nava\models\
  en-fa.tzf
  silero_vad.onnx
  tinylid.bin
```

مدل ترکی (`tr-az.tzf`، حدود ۳۱ مگابایت) در دو حالت به‌صورت تنبل (Lazy) دانلود می‌شود: وقتی زبان `Turkish` یا `Auto (EN/FA/TR)` را انتخاب کنی، یا وقتی کلید ترجمه را نگه داری و زبان گفتار ترکی باشد. اگر آفلاین باشی، این دانلود متوقف نمی‌کند و دیکتهٔ فارسی/انگلیسی همچنان کار می‌کند.

از آن به بعد دیکته هیچ اتصال اینترنتی لازم ندارد.

۴. کلید `Alt` چپ را نگه دار، حرف بزن، و رها کن.
متن روی کلیپ‌بورد ویندوز کپی می‌شود و در همان کادری که مکان‌نماست پیست می‌شود.

## استفادهٔ روزمره

- **پنجرهٔ کنترل:** انتخاب زبان (`Persian` / `English` / `Turkish` / `Auto (EN/FA)` / `Auto (EN/FA/TR)`)، انتخاب کلید میانبر، انتخاب میکروفون، کلید ترجمه (`Translate`) و زبان مقصد (`Translate To`)، سوییچ‌های `Auto-paste` و `Start with Windows`، نمایش آخرین متن، دکمه‌های `Paste again` و `Copy last text`، و شمارش وضعیت.
- **ترجمهٔ مستقیم گفتار:** کلید `Translate` (پیش‌فرض `Left Ctrl + Left Alt`) را نگه دار، حرف بزن، رها کن. در حین ضبط پیل شناور `Listening (→ TR)…` و بعد `Translating…` را نشان می‌دهد و متن ترجمه‌شده مستقیم پیست می‌شود. ترتیب نگه‌داشتن `Ctrl` و `Alt` مهم نیست (اول `Ctrl` بعد `Alt` یا برعکس). اگر کلید `Alt` چپ را به‌تنهایی نگه داری، مثل قبل دیکتهٔ آفلاین انجام می‌شود. در صورت تداخل با صفحه‌کلیدهایی که `AltGr` دارند، کلید ترجمه را به `Left Ctrl + Left Shift` یا `F9` یا `Off` تغییر بده.
- **سینی سیستم:** بستن پنجره یعنی نوا در سینی سیستم می‌ماند. خروج کامل از منوی کلیک راست آیکون سینی است. فقط یک نسخه از نوا هم‌زمان اجرا می‌شود.
- **تاریخچه (`History`):** دکمهٔ `History` در بالای پنجره، فهرست رونویسی‌های ۵ روز اخیر را با زمان محلی، برچسب زبان، پیش‌نمایش متن و دکمهٔ `Copy` نشان می‌دهد. `Clear history` همهٔ موارد را فوراً پاک می‌کند.
- **تنظیمات:** در `%APPDATA%\Nava\settings.ini` نگه داشته می‌شود (زبان، کلید میانبر، کلید ترجمه، زبان مقصد ترجمه، پیست خودکار، میکروفون).
- **تاریخچه:** در `%APPDATA%\Nava\history.jsonl` نگه داشته می‌شود (حداکثر ۵۰۰ مورد، فقط ۵ روز اخیر).
- اگر بعداً مدل‌ها را پاک کنی، نوا در اجرای بعدی دوباره دانلودشان می‌کند.

## میکروفون و هدست‌های Bluetooth

- فهرست دستگاه‌ها هر بار که دراپ‌داون `Microphone` را باز می‌کنی تازه‌سازی می‌شود؛ هدستی که بعد از اجرای نوا روشن یا وصل شده هم همان لحظه دیده می‌شود.
- نام کامل دستگاه‌ها از WASAPI خوانده می‌شود (نه WinMM که نام‌ها را در ۳۱ کاراکتر می‌بُرد)، بنابراین هدست‌های Bluetooth با نام کامل و خوانا نمایش داده می‌شوند؛ مثل `Headset (AirPods Pro Hands-Free)`.
- میکروفون‌های Hands-Free بلوتوث ممکن است برای بیدار شدن از حالت خواب ۰٫۵ تا ۱ ثانیه وقت بخواهند؛ نوا چند بار تلاش می‌کند و اگر آماده نشد، بدون خطا به `System default` برمی‌گردد.
- اگر میکروفونِ ذخیره‌شده هنگام شروع ضبط قطع شده باشد، ضبط با میکروفون پیش‌فرض ویندوز ادامه پیدا می‌کند و در نوار وضعیت `Listening… (System default)` نمایش داده می‌شود.

## کار با ویندوز راه دور (Remote Desktop / mstsc.exe)

- در پنجرهٔ Remote Desktop Connection → Show Options → تب Local Resources مطمئن شو تیک **Clipboard** روشن است.
  همین گزینه باعث می‌شود متن از کامپیوتر میزبان به جلسهٔ ریموت منتقل شود.
- در همان تب Local Resources بخش **Keyboard**: برای اینکه کلیدها در حالت تمام‌صفحه به ویندوز راه دور برسند، گزینهٔ
  "Apply Windows key combinations" را روی "On the remote computer" بگذار.
  اگر `Alt` در حالت تمام‌صفحه درست رفتار نکرد، از پنجرهٔ نوا کلید میانبر را روی `Ctrl+Space` یا `F8` بگذار.
- ترتیب کار نوا برای RDP: اول متن در کلیپ‌بورد ویندوز میزبان کپی می‌شود، حدود ۱۰۰ میلی‌ثانیه صبر می‌شود تا Clipboard Redirection متن را به جلسهٔ ریموت همگام کند، و بعد `Ctrl+V` فرستاده می‌شود.
- اگر پیست خودکار داخل VM انجام نشد، متن قطعاً روی کلیپ‌بورد است؛ با `Ctrl+Shift+V` (یا `Ctrl+V`) دوباره پیست کن.
- کلید ترجمه (`Left Ctrl + Left Alt`) هم مثل کلید دیکته از اولویت هوک در RDP تمام‌صفحه استفاده می‌کند.
- اگر داخل پنجره‌ای با دسترسی Administrator هستی و پیست خودکار کار نکرد، نوا را با Run as administrator اجرا کن.

## حریم خصوصی و امنیت

- **تشخیص گفتار ۱۰۰٪ محلی است:** صدا فقط روی همان کامپیوتر پردازش می‌شود و هیچ صوتی به هیچ سرور یا سرویسی ارسال نمی‌شود (صفر تلمتری صوتی). نوا هیچ حساب کاربری یا ورودی ندارد.
- **تنها ارتباط‌های شبکه‌ای:**
  ۱. بار اول، دانلود مدل‌های اصلی از مخزن رسمی HuggingFace در `https://huggingface.co/TelegramMessenger/TinyASR` (و مدل اختیاری `tr-az.tzf` وقتی ترکی انتخاب شود).
  ۲. وقتی دکمه/لینک `Check for updates` را بزنی، یک درخواست HTTPS خواندنی به GitHub Releases API (`api.github.com`) برای مقایسهٔ شمارهٔ نسخه.
  ۳. فقط وقتی کلید ترجمه را نگه داری: متن رونویسی‌شده (فقط متن، هرگز صدا) به سرویس ترجمهٔ Google (`translate.googleapis.com` و در صورت خطا `clients5.google.com`) ارسال می‌شود تا ترجمه شود. دیکتهٔ معمولی هیچ تماس شبکه‌ای ندارد.
- فایل‌های مدل فقط از آدرس‌های رسمی مخزن `TelegramMessenger/TinyASR` دریافت می‌شوند؛ هیچ باینری از پیش ساخته‌شدهٔ دیگری اجرا نمی‌شود.
- تنها داده‌ای که روی دیسک می‌ماند، تنظیمات و تاریخچهٔ ۵ روزه در `%APPDATA%\Nava\` است. `Clear history` تاریخچه را فوراً پاک می‌کند و موارد قدیمی‌تر از ۵ روز خودکار حذف می‌شوند.
- **بدون دسترسی Administrator:** نوا هیچ سرویس یا درایوری نصب نمی‌کند. تنها تغییر اختیاری در ویندوز، مقدار `Nava` در `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` است که با سوییچ `Start with Windows` نوشته یا حذف می‌شود.
- **سورس باز و قابل بازبینی:** همهٔ کد در همین مخزن است؛ فونت `Vazirmatn` و آیکون هم داخل `assets/` هستند.

## اعتبار و مجوز

- هستهٔ تشخیص گفتار: **tinyasr** از `dkaraush` با مجوز Apache-2.0 — کد آن در `vendor/tinyasr/` همراه این مخزن است.
  https://github.com/dkaraush/tinyasr
- مدل‌ها: `TelegramMessenger/TinyASR` در HuggingFace با مجوز Apache-2.0
  https://huggingface.co/TelegramMessenger/TinyASR
- فونت `Vazirmatn` با مجوز SIL OFL 1.1 داخل فایل اجرایی جاسازی شده است.
- نوا: مجوز MIT (فایل `LICENSE`).

## ساخت از سورس

با Rust stable روی ویندوز:

```
cargo build --release
```

خروجی:

```
target\release\Nava.exe
```

## English overview

Nava is a portable Windows dictation app: hold a key, speak, release, and the text is pasted wherever your cursor is. Speech recognition runs entirely on-device with tinyasr (Apache-2.0) in English, Persian and Turkish (plus automatic language detection) — dictation is fully offline and no audio leaves the machine. A separate hold-to-translate hotkey (default Left Ctrl + Left Alt) sends only the transcript text to Google's public translate endpoint and pastes the translation into Turkish, English or Persian; if translation is unavailable the original text stays on the clipboard. The other network calls are the first-run model download from the official HuggingFace repository (`TelegramMessenger/TinyASR`, including the optional Turkish model when selected) and an on-demand GitHub Releases version check. Settings and the 5-day transcript history live in `%APPDATA%\Nava`. No admin rights are required; optional autostart is a per-user `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` value toggled from the UI. MIT licensed.
