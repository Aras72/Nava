<p align="center">
  <img src="assets/icon.png" width="112" alt="Nava">
</p>

<h1 align="center">Nava (نوا)</h1>

<p align="center">
  <a href="https://github.com/Aras72/Nava/releases/latest/download/Nava.exe"><img src="https://img.shields.io/badge/Windows-Download%20Nava.exe-E2C799?style=for-the-badge&logo=windows&logoColor=0B0C0E" alt="Download Nava.exe for Windows"></a>
  &nbsp;
  <a href="https://github.com/Aras72/Nava/releases/download/android-v1.1.0/Nava.apk"><img src="https://img.shields.io/badge/Android-Download%20Nava.apk-7CC4FA?style=for-the-badge&logo=android&logoColor=0B0C0E" alt="Download Nava.apk for Android"></a>
</p>

<p align="center">
  <sub>ویندوز: <a href="https://github.com/Aras72/Nava/releases/tag/v1.8.0"><code>v1.8.0</code> (<code>Nava.exe</code>)</a> &nbsp;·&nbsp; اندروید: <a href="https://github.com/Aras72/Nava/releases/tag/android-v1.1.0"><code>android-v1.1.0</code> (<code>Nava.apk</code>)</a> &nbsp;·&nbsp; <a href="https://github.com/Aras72/Nava/releases">همهٔ نسخه‌ها</a></sub>
</p>

<p align="center">دیکتهٔ صوتی آفلاین برای ویندوز — فارسی، انگلیسی، ترکی و تشخیص خودکار زبان.<br>یک فایل اجرایی، بدون نصب‌کننده، بدون نیاز به دسترسی Administrator.</p>

---

## ویژگی‌ها

- **کاملاً آفلاین** — تشخیص گفتار روی همان دستگاه انجام می‌شود: فارسی، انگلیسی، ترکی و حالت‌های خودکار `Auto (EN/FA)` و `Auto (EN/FA/TR)` (تشخیص خودکار زبان با `tinylid`).
- **ترجمهٔ مستقیم گفتار (Speak-to-Translate)** — با نگه‌داشتن کلید جدا (`Left Ctrl + Left Alt` به‌صورت پیش‌فرض؛ یا `Left Ctrl + Left Shift`، `F9`، `Off`) حرف بزن و رها کن تا متن به زبان مقصد (`Turkish` / `English` / `Persian`) ترجمه شود و مستقیم پیست شود. دیکتهٔ معمولی همچنان ۱۰۰٪ آفلاین است؛ ترجمهٔ محلی (v1.7.0) متن را روی همان کامپیوتر و بدون اینترنت ترجمه می‌کند و فقط اگر مدل محلی آماده نباشد یا خطا بدهد، متن (نه صدا) به زنجیرهٔ آنلاین می‌رود. اگر همه شکست بخورند، متن اصلی روی کلیپ‌بورد می‌ماند و چیزی اشتباه پیست نمی‌شود.
- **ترجمهٔ محلی و آفلاین با اولویت اول (v1.7.0)** — موتور ترجمهٔ سبک **tinytranslate** (خالص Rust، بدون وابستگی بیرونی، مجوز Apache-2.0) همراه سورس در `vendor/tinytranslate/` این مخزن قرار دارد و در هر دو مسیر ترجمه (ترجمهٔ مستقیم گفتار و زیرنویس زنده) **اولویت اول** است. بسته‌های مدل آن (`core.ttpack` + زبان‌های `en` / `fa` / `tr` در هر دو جهت؛ ۱۰ فایل، حدود ۷۵ مگابایت فشرده) در پس‌زمینه و تنبل فقط وقتی اولین بار ترجمه (یا زیرنویس زنده) را شروع کنی دانلود و در `%APPDATA%\Nava\models\tinytranslate\` ذخیره می‌شوند؛ بعد از آن ترجمهٔ فارسی↔انگلیسی↔ترکی کاملاً آفلاین و در حدود ۵۰ تا ۱۵۰ میلی‌ثانیه انجام می‌شود و در نوار وضعیت `via Local` نشان داده می‌شود. دانلود هرگز جلوی شروع برنامه یا دیکتهٔ آفلاین را نمی‌گیرد؛ اگر اینترنت نباشد یا بسته‌ای نباشد، بی‌وقفه نوبت به جمینای و زنجیرهٔ آنلاین می‌رسد. ترتیب دانلود بسته‌ها `core` → `en` → `fa` → `tr` است تا `en↔fa` زودتر آماده شود.
- **زنجیرهٔ چندسرویسی ترجمه (v1.4.1)** — اگر ترجمهٔ محلی در دسترس نباشد یا خطا بدهد، نوا خودکار سراغ سرویس‌های آنلاین می‌رود: **Gemini** (اگر کلید ذخیره شده باشد) و بعد `translate.googleapis.com` → `clients5.google.com` → **MyMemory** → **Lingva** (عمومی). پروکسی اختیاری `HTTP` / `HTTPS` / `SOCKS5` هم از دکمهٔ `Net / AI` در بالای پنجره تنظیم می‌شود؛ جزئیات پایین‌تر.
- **ترجمهٔ طبیعی با کلید اختیاری جمینای (v1.6.0)** — اگر کلید API رایگان Gemini را از `aistudio.google.com/apikey` بگیری و در صفحهٔ `Net / AI` وارد کنی، نوا بعد از موتور محلی (وقتی بسته‌های محلی آماده نباشند) با مدل سریع `gemini-3.5-flash-lite` ترجمه می‌کند (در ترجمهٔ مستقیم و زیرنویس زنده، با دو خط آخر به‌عنوان زمینه برای اصطلاحات و لحن گفتاری) و در نوار وضعیت `via Gemini` نشان داده می‌شود. اگر کلید خالی باشد یا جمینای خطا بدهد (کلید نامعتبر، سهمیهٔ ۴۲۹، تایم‌اوت)، بی‌وقفه همان زنجیرهٔ رایگان قبلی ادامه می‌دهد. کلید فقط در `%APPDATA%\Nava\settings.ini` با `gemini_key=` ذخیره می‌شود و هرگز در لاگ نمی‌آید؛ در صفحه هم به‌صورت پوشیده (`••••`) نمایش داده می‌شود.
- **بهینه‌سازی v1.6.1 (زیرنویس سریع‌تر، فال‌بک بدون توقف، دکمهٔ بازتر)** — سقف قطعهٔ گفتار پیوسته از `~1.6s` به `~1.2s` رسید تا زیرنویس زنده زودتر بیاید (مکث `~240ms` و حداقل گفتار `~0.45s` و حذف سکوت/صدای کوتاه دست‌نخورده). اگر جمینای خطا بدهد، در همان درخواست بی‌درنگ به زنجیرهٔ رایگان می‌افتد و برای درخواست‌های بعدی چند ثانیه از آن فاصله می‌گیرد: `429` → ۶۰ ثانیه، `400/401/403/404` → ۱۸۰ ثانیه، تایم‌اوت/شبکه/`5xx` → ۲۰ ثانیه؛ ذخیرهٔ کلید تازه در `Net / AI` این مکث را فوری صفر می‌کند. دکمهٔ `Net / AI` در هدر عریض‌تر شد (۷۶ پیکسل منطقی با همان ارتفاع باریک) تا متنش به لبه نچسبد؛ ارتفاع پنجره همان `822` است.
- **بهینه‌سازی v1.7.1 (جمله‌های کامل‌تر در زیرنویس زنده)** — سقف قطعهٔ گفتار پیوسته از `~1.2s` به `~1.6s` و مکث پایان جمله از `~240ms` به `~360ms` رسید تا موتور آفلاین `tinytranslate` جمله‌های کامل‌تر و طبیعی‌تری بگیرد و ترجمه روان‌تر خوانده شود (همین تغییر در نوا اندروید ۱.۰.۳ هم اعمال شد).
- **ترجمهٔ کامل زیرنویس یوتیوب (v1.8.0 در ویندوز / v1.1.0 در اندروید)** — بدون هیچ افزونهٔ مرورگر یا ابزار بیرونی: در بالای پنجره دکمهٔ `YouTube` را بزن، لینک ویدیو را بچسبان (در اندروید می‌توانی مستقیم از دکمهٔ اشتراک خود یوتیوب لینک را به نوا بفرستی) و `Translate` را بزن. نوا زیرنویس‌های خود یوتیوب را با زمان‌بندی از `youtubei/v1/player` می‌گیرد (بدون `yt-dlp`)، تکه‌های کوتاه را به جمله‌های خوانا (حدود ۱٫۸ تا ۶ ثانیه) تبدیل می‌کند و هر خط را اول با `tinytranslate` آفلاین و (در ویندوز اگر بسته‌های محلی نبودند) با زنجیرهٔ آنلاین به زبان `Translate To` ترجمه می‌کند؛ نوار پیشرفت زنده درصد و تعداد خط‌ها را نشان می‌دهد (`Fetching captions…` → `Translating 42% (95 / 225 lines)…` → `Ready!`). بعد با `Open video` ویدیو با زیرنویس هماهنگ و سینمایی `Vazirmatn` (راست‌به‌چپ برای فارسی، تمام‌صفحه، `A-`/`A+` و `Show original` دوزبانه) باز می‌شود؛ روی ویندوز در مرورگر پیش‌فرض (از یک سرور کوچک `127.0.0.1` تا خطای ۱۵۳ یوتیوب رخ ندهد) و روی اندروید داخل خود برنامه با پیل زیرنویس بومی که حتی در تمام‌صفحه روی ویدیو می‌ماند. اگر زبان زیرنویس ویدیو از قبل همان زبان مقصد باشد، بدون ترجمه مستقیم استفاده می‌شود. `Save .srt` (ویندوز، در `Downloads` و نمایش در Explorer) و `Share .srt` (اندروید) فایل زیرنویس را هم می‌دهند. اگر ویدیو زیرنویس نداشته باشد، لینک نامعتبر باشد یا یوتیوب درخواست را محدود کند، پیام واضح نشان داده می‌شود؛ اگر صاحب ویدیو جای‌گذاری را بسته باشد (`YouTube error 101/150`) همان داخل پخش‌کننده اطلاع می‌دهد و زیرنویس ذخیره‌شده در دسترس است.
- **تک‌فایل و قابل حمل** — فقط `Nava.exe`؛ نه نصب‌کننده، نه پایتون، نه runtime جدا.
- **نگه دار، حرف بزن، رها کن** — کلید پیش‌فرض `Alt` چپ است و قابل تغییر به `Alt` راست، `Ctrl+Space` یا `F8`. ترکیب‌های ویندوز مثل `Alt+Tab` و `Alt+F4` دست‌نخورده می‌مانند.
- **پیست خودکار** — متن در همان کادری که مکان‌نماست پیست می‌شود؛ `Ctrl+Shift+V` همیشه آخرین متن را دوباره پیست می‌کند. برای Remote Desktop حدود ۱۰۰ میلی‌ثانیه صبر می‌شود تا Clipboard Redirection همگام شود.
- **انتخاب میکروفون** — از `System default` یا هر دستگاه ورودی متصل؛ نام کامل هدست‌های Bluetooth (Hands-Free / HFP) نمایش داده می‌شود. اگر هدستِ ذخیره‌شده قطع باشد، بی‌صدا به `System default` برمی‌گردد.
- **Start with Windows** — سوییچ روشن/خاموش برای اجرای خودکار با ورود به ویندوز؛ در سینی سیستم و بی‌صدا.
- **تاریخچهٔ ۵ روزه** — رونویسی‌های اخیر با زمان، برچسب زبان (`FA` / `EN` / `TR` و برچسب ترجمه مثل `FA→TR`) و دکمهٔ `Copy`؛ پاک‌کردن دستی با `Clear history`. موارد قدیمی‌تر از ۵ روز خودکار حذف می‌شوند.
- **Check for updates** — بررسی نسخهٔ جدید از GitHub Releases و بازکردن صفحهٔ انتشار در مرورگر پیش‌فرض.
- **زیرنویس زندهٔ صدای سیستم (v1.5.0)** — با روشن‌کردن سوییچ `Live subtitles` در کارت `STATUS`، نوا صدای در حال پخش سیستم (ویدیو، جلسه، فیلم، مرورگر) را از طریق WASAPI Loopback می‌گیرد، جمله‌به‌جمله با مدل‌های محلی رونویسی می‌کند، در صورت نیاز با همان زنجیرهٔ ترجمه و همان تنظیم `Translate To` ترجمه می‌کند و در یک کپسول شناور همیشه‌روی‌صفحه (فارسی راست‌به‌چپ با Vazirmatn، انگلیسی/ترکی چپ‌به‌راست) نشان می‌دهد. این کپسول را می‌توان با ماوس به هر جای صفحه (حتی مانیتور دوم) کشید؛ جای آن در `settings.ini` ذخیره می‌شود. دکمهٔ `×` گوشهٔ کپسول یا خاموش‌کردن سوییچ، جریان صدا را همان لحظه قطع می‌کند. **این قابلیت در هر بار اجرا به‌صورت پیش‌فرض خاموش است** و تا وقتی خودت روی سوییچ کلیک نکنی هیچ صدایی از سیستم گرفته نمی‌شود. اگر ترجمه آفلاین باشد متن اصلی با نشانهٔ کوچک `• offline` نمایش داده می‌شود.

## دانلود و شروع سریع

۱. از بخش Releases فایل `Nava.exe` را دانلود کن:

https://github.com/Aras72/Nava/releases/latest

برای اندروید (فایل `Nava.apk`) به بخش «نوا برای اندروید» در پایین همین صفحه نگاه کن.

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

بسته‌های ترجمهٔ محلی (v1.7.0، حدود ۷۵ مگابایت فشرده) بار اولی که ترجمهٔ مستقیم یا زیرنویس زنده را شروع کنی در پس‌زمینه دانلود و در پوشهٔ جداگانه ذخیره می‌شوند تا مدل‌های تشخیص گفتار دست‌نخورده بمانند:

```
%APPDATA%\Nava\models\tinytranslate\
  core.ttpack   en.ttpack   en_in.ttpack   en_out.ttpack
  fa.ttpack     fa_in.ttpack   fa_out.ttpack
  tr.ttpack     tr_in.ttpack   tr_out.ttpack
```

از آن به بعد دیکته و ترجمهٔ فارسی↔انگلیسی↔ترکی هیچ اتصال اینترنتی لازم ندارند.

۴. کلید `Alt` چپ را نگه دار، حرف بزن، و رها کن.
متن روی کلیپ‌بورد ویندوز کپی می‌شود و در همان کادری که مکان‌نماست پیست می‌شود.

## استفادهٔ روزمره

- **پنجرهٔ کنترل:** انتخاب زبان (`Persian` / `English` / `Turkish` / `Auto (EN/FA)` / `Auto (EN/FA/TR)`)، انتخاب کلید میانبر، انتخاب میکروفون، کلید ترجمه (`Translate`) و زبان مقصد (`Translate To`)، سوییچ‌های `Auto-paste` و `Start with Windows`، نمایش آخرین متن، دکمه‌های `Paste again` و `Copy last text`، و شمارش وضعیت. بالای کارت وضعیت سوییچ `Live subtitles` برای زیرنویس زندهٔ صدای سیستم است. بالای پنجره سه دکمهٔ `YouTube`، `History` و `Net / AI` کنار هم هستند؛ دکمهٔ `YouTube` صفحهٔ ترجمهٔ زیرنویس یوتیوب، دکمهٔ `History` تاریخچه و دکمهٔ `Net / AI` یک صفحهٔ جداگانه برای تنظیم پروکسی اختیاری و کلید اختیاری جمینای باز می‌کند (بدون تغییر ارتفاع پنجره).
- **ترجمهٔ زیرنویس یوتیوب (`YouTube`):** دکمهٔ `YouTube` در هدر صفحه‌ای با همان ارتفاع `822` باز می‌کند: کادر `YOUTUBE LINK`، دکمه‌های `Paste` و `Translate`، نوار پیشرفت با وضعیت زنده (`Fetching captions…` → `Translating 42% (95 / 225 lines)…` → `Ready!`)، دکمه‌های `Open video` و `Save .srt` که بعد از آماده‌شدن فعال می‌شوند، و `Back to Nava`. زبان مقصد همان `Translate To` صفحهٔ اصلی است. لینک فقط برای گرفتن زیرنویس عمومی به یوتیوب فرستاده می‌شود و اگر پروکسی در `Net / AI` تنظیم شده باشد همان مسیر استفاده می‌شود.
- **ترجمهٔ مستقیم گفتار:** کلید `Translate` (پیش‌فرض `Left Ctrl + Left Alt`) را نگه دار، حرف بزن، رها کن. در حین ضبط پیل شناور `Listening (→ TR)…` و بعد `Translating…` را نشان می‌دهد و متن ترجمه‌شده مستقیم پیست می‌شود. ترتیب نگه‌داشتن `Ctrl` و `Alt` مهم نیست (اول `Ctrl` بعد `Alt` یا برعکس). اگر کلید `Alt` چپ را به‌تنهایی نگه داری، مثل قبل دیکتهٔ آفلاین انجام می‌شود. در صورت تداخل با صفحه‌کلیدهایی که `AltGr` دارند، کلید ترجمه را به `Left Ctrl + Left Shift` یا `F9` یا `Off` تغییر بده.
- **سینی سیستم:** بستن پنجره یعنی نوا در سینی سیستم می‌ماند. خروج کامل از منوی کلیک راست آیکون سینی است. فقط یک نسخه از نوا هم‌زمان اجرا می‌شود.
- **تاریخچه (`History`):** دکمهٔ `History` در بالای پنجره، فهرست رونویسی‌های ۵ روز اخیر را با زمان محلی، برچسب زبان، پیش‌نمایش متن و دکمهٔ `Copy` نشان می‌دهد. `Clear history` همهٔ موارد را فوراً پاک می‌کند.
- **تنظیمات:** در `%APPDATA%\Nava\settings.ini` نگه داشته می‌شود (زبان، کلید میانبر، کلید ترجمه، زبان مقصد ترجمه، پیست خودکار، میکروفون، پروکسی اختیاری `proxy=`، کلید اختیاری جمینای `gemini_key=`، و جای کپسول زیرنویس `sub_x` / `sub_y`). روشن/خاموش‌بودن زیرنویس زنده هرگز ذخیره نمی‌شود و در هر اجرا خاموش است.
- **تاریخچه:** در `%APPDATA%\Nava\history.jsonl` نگه داشته می‌شود (حداکثر ۵۰۰ مورد، فقط ۵ روز اخیر).
- اگر بعداً مدل‌ها را پاک کنی، نوا در اجرای بعدی دوباره دانلودشان می‌کند.

## ترجمهٔ محلی و زنجیرهٔ آنلاین: اولویت‌ها و پروکسی (v1.4.1 — محلی از v1.7.0)

- **ترتیب اولویت‌ها (هر دو مسیر: ترجمهٔ مستقیم و زیرنویس زنده):**
  ۰. **Local (tinytranslate، آفلاین)** — اگر بسته‌های زبان مبدأ و مقصد روی دیسک باشند، ترجمه روی همان کامپیوتر و بدون هیچ درخواست شبکه‌ای انجام می‌شود؛ نوار وضعیت `via Local` را نشان می‌دهد. اگر بسته‌ای نباشد یا موتور محلی خطا بدهد، بی‌درنگ ادامهٔ زنجیره امتحان می‌شود.
  ۱. **Gemini** (اختیاری، فقط اگر کلید API در `Net / AI` ذخیره شده و در مکث نباشد)
  ۲. Google (`translate.googleapis.com/translate_a/single?client=gtx…`)
  ۳. Google dict (`clients5.google.com/translate_a/t?client=dict-chrome-ex…`)
  ۴. **MyMemory** (`api.mymemory.translated.net`، بدون کلید API)
  ۵. **Lingva** (نمونه‌های عمومی مثل `lingva.ml`، بدون کلید API)
- **زبان مبدأ:** زبان تشخیص‌داده‌شدهٔ گفتار (`fa` / `en` / `tr`) به سرویس‌های غیر از Google پاس داده می‌شود تا ترجمه دقیق‌تر باشد (اگر زبان مبدأ معلوم نباشد، `autodetect` / `auto`).
- **تایم‌اوت کوتاه:** هر سرویس حدود ۳٫۵ ثانیه برای اتصال و ۴٫۵ ثانیه برای دریافت وقت دارد و کل زنجیره حداکثر ~۱۴ ثانیه طول می‌کشد؛ اگر همه شکست بخورند، متن اصلی روی کلیپ‌بورد می‌ماند و پیام `Translation offline — original copied` نمایش داده می‌شود.
- **کدام سرویس جواب داد:** در نوار وضعیت کنار برچسب زبان می‌آید، مثل `Translated ✓ — fa → tr · via Local` یا `Translated ✓ — fa → tr · via MyMemory`؛ پیل شناور سادهٔ `Translated ✓` می‌ماند.
- **پروکسی اختیاری (`Net / AI` در هدر → صفحهٔ `PROXY (OPTIONAL)`):** دکمهٔ `Net / AI` کنار `History` در بالای پنجره را بزن تا صفحهٔ پروکسی و کلید جمینای باز شود؛ کادر متن، راهنمای پروتکل‌های پشتیبانی‌شده، کادر `GEMINI API KEY (OPTIONAL)` و دکمه‌های `Save` / `Clear` / `Back to Nava` آنجاست. ارتفاع پنجرهٔ اصلی دقیقاً مثل نسخهٔ قبلی می‌ماند. خالی یعنی اتصال مستقیم (تنظیمات پروکسی سیستم مثل قبل). مقدار با `Save` اعتبارسنجی و در `settings.ini` با کلید `proxy=` ذخیره می‌شود. راهنمای داخل صفحه دقیقاً این است:

  `Supports HTTP / HTTPS / SOCKS5 (e.g. 127.0.0.1:10809). MTProto not supported.`

  - `host:port` یا `http://[user:pass@]host:port` یا `https://[user:pass@]host:port` → **HTTP / HTTPS** از طریق WinHTTP (`WINHTTP_ACCESS_TYPE_NAMED_PROXY`، احراز هویت Basic با `WinHttpSetCredentials`).
  - `socks5://[user:pass@]host:port` (و `socks5h://…`) و لینک‌های `tg://socks?server=…&port=…&user=…&pass=…` (و `tg://http?…`) → **SOCKS5** از طریق `curl.exe` داخلی ویندوز (`%SystemRoot%\System32\curl.exe`، در ویندوز ۱۰ نسخهٔ ۱۸۰۳ به بعد و ویندوز ۱۱ موجود است) با `socks5h://` (DNS از سمت پروکسی) و TLS ویندوز. اگر `curl.exe` نبود، خطای پروکسی در نوار وضعیت نشان داده می‌شود.
  - **Telegram MTProto پشتیبانی نمی‌شود.** لینک `tg://proxy?server=…&port=…&secret=…` (MTProto) کار نمی‌کند؛ فقط `tg://socks` (SOCKS5) و `tg://http` (HTTP) قابل استفاده‌اند.
  - اگر ورودی نامعتبر باشد، `Save` آن را ذخیره نمی‌کند و خطای `Invalid proxy — …` در همان صفحه نشان داده می‌شود. اگر پروکسی ذخیره‌شده کار نکند (خطای احراز هویت، قطع بودن)، متن اصلی کپی می‌شود و پیام `Translation failed — check the proxy setting — original copied` نمایش داده می‌شود.
- **کلید اختیاری جمینای (v1.6.0):** در همان صفحه زیر بخش پروکسی، کادر `GEMINI API KEY (OPTIONAL)` با راهنمای `Free key: aistudio.google.com/apikey · Blank = free fallback` هست. کلید با `ES_PASSWORD` پوشیده تایپ و ذخیره می‌شود؛ `Save` هم پروکسی و هم کلید (بدون فاصلهٔ اضافه) را ذخیره می‌کند و برای پاک‌کردن کلید کافی است کادرش را خالی کنی و `Save` بزنی (`Clear` فقط پروکسی را پاک می‌کند). وقتی کلید ذخیره شده باشد، اگر ترجمهٔ محلی در دسترس نباشد، با `POST https://generativelanguage.googleapis.com/v1beta/models/gemini-3.5-flash-lite:generateContent?key=…` ترجمه می‌شود — از همان مسیر پروکسی WinHTTP یا `curl.exe` (SOCKS5) — با مهلت کوتاه حدود ۳ ثانیه در زیرنویس زنده و ۵ ثانیه در ترجمهٔ مستقیم. در زیرنویس زنده دو خط قبلیِ منبع به‌عنوان زمینه فرستاده می‌شود و با خاموش‌شدن زیرنویس پاک می‌شود. هر خطا (کلید نامعتبر، ۴۲۹، ۴۰۴، تایم‌اوت، شبکهٔ بسته) بی‌درنگ به همان زنجیرهٔ رایگان چهارسرویسی برمی‌گردد. از v1.6.1 اگر جمینای خطا بدهد، درخواست‌های بعدی هم مدتی از آن صرف‌نظر می‌کنند (۴۲۹: ۶۰ ثانیه، ۴۰۰/۴۰۱/۴۰۳/۴۰۴: ۱۸۰ ثانیه، تایم‌اوت/شبکه/۵xx: ۲۰ ثانیه) و با `Save` کلید تازه این مکث فوری پاک می‌شود؛ خطاهای محتوایی مثل بلاک‌شدن ایمنی یا پاسخ خالی مکثی نمی‌سازند. آدرس درخواست در مسیر SOCKS5 حالا از stdin به `curl.exe` می‌رود تا کلید در خط فرمان دیده نشود.

## زیرنویس زندهٔ صدای سیستم (v1.5.0 — سریع‌تر در v1.5.1 و v1.5.2)

- **روشن‌کردن:** در پنجرهٔ نوا، بالای کارت `STATUS` کنار برچسب `Live subtitles` یک سوییچ کوچک هست (چون جایی در هدر برای دکمهٔ جدید نبود و ارتفاع پنجره دقیقاً `822` مانده). با کلیک روی آن، زیرنویس زنده روشن می‌شود و کپسول شناور پایین صفحه ظاهر می‌شود.
- **همیشه خاموش در شروع:** وضعیت روشن/خاموش ذخیره نمی‌شود؛ هر بار که نوا اجرا شود سوییچ خاموش است و تا وقتی خودت کلیک نکنی، نوا هیچ استریم WASAPI Loopback یا دسترسی به صدای سیستم باز نمی‌کند. خاموش‌کردن سوییچ یا زدن `×` روی کپسول، استریم را همان لحظه قطع و آزاد می‌کند.
- **کپسول شناور:** یک کارت مات تیره (`~680×92` منطقی، با DPI مقیاس می‌شود) که همیشه روی پنجره‌ها (مرورگر تمام‌صفحه، پلیر، Remote Desktop) می‌ماند. هر جای کارت را بگیری و بکشی، کپسول جابه‌جا می‌شود؛ موقعیت آن (فقط `sub_x` / `sub_y`) در `settings.ini` ذخیره و در اجرای بعدی بازیابی می‌شود. اگر مانیتورِ آن محدوده دیگر وجود نداشته باشد، کپسول به‌صورت خودکار داخل دسکتاپ مجازی فعلی محدود می‌شود؛ در غیر این صورت پیش‌فرض پایین‌وسط صفحه، بالای تسک‌بار است.
- **نوشتار:** متن فارسی با `Vazirmatn` راست‌به‌چپ (`RTL`) و متن انگلیسی/ترکی با `Segoe UI` چپ‌به‌راست، حداکثر دو خط، رنگ سفید استخوانی `#F5F7FA`؛ حداکثر دو خط روی کادر، اگر متن طولانی‌تر بود کلمات جدیدتر اولویت دارند. نقطهٔ وضعیت سمت چپ: کهرباییِ چشمک‌زن تا رسیدن اولین جمله، آبی هنگام نمایش زیرنویس، قرمز برای خطای دستگاه صدا.
- **متن انتظار:** تا رسیدن اولین جمله، `Live Subtitles · Listening to system audio…` همراه با راهنمای `Drag to move` نمایش داده می‌شود.
- **جریان تشخیص و ترجمه:** صدا استریو/چندکاناله به مونوی `16 kHz` تبدیل می‌شود. یک VAD سبک بر اساس انرژی، جمله‌ها را جدا می‌کند: بعد از `~360ms` سکوت (با حداقل `~0.45s` گفتار) یا حداکثر در `~1.6s` برای گفتار پیوسته (در v1.6.1 تا v1.7.0 برابر `~1.2s` بود)، یک قطعه برای رونویسی فرستاده می‌شود؛ سکوت محض و صدای کوتاه‌تر از `~0.45s` اصلاً ارسال نمی‌شود. زبان همان تنظیم `Language` است (`Auto (EN/FA/TR)` وقتی مدل ترکی دانلود شده باشد، در غیر این صورت `Auto (EN/FA)`، یا زبان تکیِ انتخاب‌شده). در حالت `Auto` برای گفتار پیوسته، تشخیص زبان (`tinylid`) فقط هر ۴ قطعه یک بار (یا بعد از سکوت طولانی، متن خالی/خیلی کوتاه، یا تغییر زبان) دوباره اجرا می‌شود تا هر قطعهٔ کوتاه معطل تشخیص زبان نشود. اگر زبان تشخیص‌داده‌شده با `Translate To` یکی باشد، متن اصلی بدون ترجمه نمایش داده می‌شود؛ وگرنه اول با موتور محلی `tinytranslate` (اگر بسته‌ها آماده باشند، آفلاین) و در غیر این صورت با همان زنجیرهٔ ترجمهٔ آنلاین (`Gemini` → `Google gtx → Google dict → MyMemory → Lingva`) و همان `Translate To` و همان تنظیم `Proxy` ترجمه می‌شود. آخرین ارائه‌دهنده‌ای که موفق جواب داده کش می‌شود و در جمله‌های بعدی اول از همان امتحان می‌شود، با مهلت کوتاه `~2.2s` برای هر ارائه‌دهنده در زیرنویس زنده. اگر ترجمه شکست بخورد (آفلاین/محدودیت نرخ)، متن اصلی می‌ماند و نشانهٔ کوچک `• offline` کنار عنوان اضافه می‌شود. **رونویسی و ترجمه در v1.5.2 جدا شده‌اند:** رونویسی آفلاین در یک رشتهٔ جداگانه انجام می‌شود و هر جمله را به یک صف کوتاه FIFO (حداکثر ۳ جملهٔ در انتظار) می‌دهد؛ رشتهٔ ترجمه جمله‌ها را به همان ترتیب یکی‌یکی ترجمه می‌کند و فقط جمله‌ای که از جملهٔ نمایش‌داده‌شده جدیدتر باشد روی کپسول می‌نشیند. پس مکث طولانی ترجمهٔ اینترنتی دیگر باعث نمی‌شود جملهٔ بعدی جای جملهٔ قبلی را بگیرد یا جمله‌ای از دیالوگ حذف شود؛ فقط اگر شبکه واقعاً طولانی قطع باشد و بیش از ۳ جمله در صف بمانند، قدیمی‌ترین جملهٔ در انتظار کنار گذاشته می‌شود تا زیرنویس عقب نماند. با خاموش‌کردن زیرنویس، هر دو صف خالی و هر ترجمهٔ در جریان دور ریخته می‌شود.
- **اولویت دیکتهٔ میکروفون:** ضبط با کلید میانبر (دیکته یا ترجمهٔ مستقیم) همیشه اولویت دارد؛ وقتی در حال ضبط باشی، پردازش قطعه‌های صدای سیستم تا پایان آن ضبط متوقف می‌شود و بعد ادامه پیدا می‌کند.
- **خطای دستگاه صدا:** اگر هیچ دستگاه خروجی صدا وجود نداشته باشد، کپسول `No system audio device` را نشان می‌دهد و نوا هر چند ثانیه بی‌صدا دوباره تلاش می‌کند. اگر دستگاه وسط کار عوض/قطع شود، کپسول `Audio stream stopped` را نشان می‌دهد و نوا خودکار استریم را با دستگاه جدید باز می‌کند. هیچ‌کدام باعث کرش نمی‌شوند.
- **حریم خصوصی:** فقط وقتی سوییچ روشن است صدای پخش‌شدهٔ سیستم خوانده می‌شود؛ این صدا فقط روی همان کامپیوتر و با مدل محلی رونویسی می‌شود و هرگز آپلود نمی‌شود. دقیقاً مثل دیکتهٔ معمولی، فقط متنِ رونویسی‌شده (نه صدا) در صورت نیاز برای ترجمه به همان زنجیرهٔ سرویس‌های ترجمهٔ بخش بالا می‌رود.

## نوا برای اندروید (v1.1.0)

نسخهٔ اندروید نوا همان موتور آفلاین ویندوز (`tinyasr` + `tinytranslate`) را داخل یک هستهٔ Rust/JNI به نام `nava-core` دارد؛ کد آن در پوشهٔ `android/` همین مخزن است و هیچ کد موتوری تکرار نشده است.

- **فایل نصب:** `Nava.apk` (اندروید ۸ به بالا، ۶۴ بیتی arm64) — در بخش Releases با تگ `android-v1.1.0` و کاملاً جدا از نسخهٔ ویندوز (`v*`). این APK با کلید ثابت انتشار (`CN=Nava`) امضا می‌شود تا آپدیت‌های بعدی درجا روی نسخهٔ قبلی نصب شوند؛ نسخه‌های ۱.۰.۰ و ۱.۰.۱ با کلید موقت دیباگ امضا شده بودند، پس برای رفتن به ۱.۰.۲ یک‌بار حذف نسخهٔ قبلی لازم است (و بعد از آن دیگر نه). نصب مستقیم است و «نصب برنامه‌های ناشناس» می‌خواهد؛ نسخهٔ اندروید هیچ‌وقت نسخهٔ Latest ویندوز را عوض نمی‌کند.
- **ترجمهٔ زیرنویس یوتیوب (v1.1.0):** کارت `YOUTUBE SUBTITLES` در صفحهٔ اصلی: کادر لینک، دکمه‌های `Paste` و `Translate`، نوار پیشرفت زنده (`Fetching captions…` → `Translating 42% (95 / 225 lines)…` → `Ready!`) و بعد `Open video` و `Share .srt`. با `ACTION_SEND` (`text/plain`) می‌توانی از دکمهٔ اشتراک اپ یوتیوب لینک را مستقیم به نوا بفرستی تا خودکار در کادر پر شود. ترجمه کاملاً آفلاین با `tinytranslate` و زبان مقصد `Translate To` است؛ اگر زیرنویس ویدیو از قبل به همان زبان باشد بدون ترجمه استفاده می‌شود. پخش‌کننده (`YouTubePlayerActivity`) یک WebView با سرور محلی `127.0.0.1` (برای جلوگیری از خطای ۱۵۳ یوتیوب) است و زیرنویس هماهنگ `Vazirmatn` را در یک پیل بومی روی ویدیو نشان می‌دهد که در تمام‌صفحه هم می‌ماند؛ دکمه‌های بومی `Full screen`، `A-`، `A+` و `Original` (نمایش هم‌زمان خط اصلی) بالای صفحه هستند. `Share .srt` فایل زیرنویس را با اشتراک‌گذاری اندروید می‌فرستد. اگر ویدیو زیرنویس نداشته باشد، لینک نامعتبر باشد یا جای‌گذاری بسته باشد (`101/150`)، پیام واضح نشان داده می‌شود.
- **چرخش صفحه و حالت افقی (v1.0.3):** لبهٔ شناور و نوار زیرنویس حالا با چرخش گوشی خودشان را با ابعاد واقعی صفحهٔ جدید هماهنگ می‌کنند: لبهٔ شناور دوباره به لبهٔ راست/چپِ واقعی می‌چسبد (و اگر پنل باز باشد همان‌جا مهار می‌شود)، نوار زیرنویس دوباره وسط صفحه افقی و نزدیک پایین (مثل زیرنویس یوتیوب/نتفلیکس) می‌نشیند و عرضش در افقی حداکثر حدود `660dp` است؛ حاشیهٔ امن نوار وضعیت، نوار ناوبری و بریدگی دوربین هم رعایت می‌شود.
- **نوار زیرنویس فشرده و تمیز (v1.0.3):** نوار زیرنویس از کادر سیاه بلند به یک پیل تیرهٔ نیمه‌شفاف با ارتفاع جمع‌وجور (پدینگ عمودی `8dp`، متن `15.5sp` وزیرمتن در وسط، دکمهٔ کوچک `×` در کنار) تبدیل شد تا فضای خالی بالا و پایین متن حذف شود.
- **قطعه‌بندی کامل‌تر برای ترجمهٔ آفلاین (v1.0.3):** سقف قطعهٔ گفتار پیوسته به `1600ms` و مکث پایان جمله به `360ms` رسید تا `tinytranslate` جمله‌های کامل‌تر و روان‌تری ترجمه کند.
- **آپدیت درجا:** پایین صفحه، کنار شمارهٔ نسخه، دکمهٔ `Check for updates` نسخه‌های `android-v*` را از Releases می‌خواند؛ اگر نسخهٔ تازه‌تر بود `Nava.apk` را داخل خود برنامه دانلود می‌کند (با درصد پیشرفت) و نصب‌کنندهٔ اندروید را باز می‌کند که روی همان نسخه نصب می‌کند — مدل‌ها، تنظیمات و تاریخچه دست‌نخورده می‌مانند. اگر امضای نسخهٔ نصب‌شده با نسخهٔ تازه یکی نباشد، اندروید همان یک‌بار حذف نسخهٔ قبلی را می‌خواهد.
- **لبهٔ بالایی و پایینی:** برنامه در اندروید ۱۵ (که پیش‌فرض edge-to-edge است) حالا دقیقاً به اندازهٔ نوار وضعیت، بریدگی دوربین و نوار ناوبری/اشاره از بالا و پایین فاصله می‌گیرد؛ هدر زیر نوار وضعیت و دکمه‌های پایین زیر نوار اشاره نمی‌روند و چیدمان جمع‌وجورتر است (تارگت لمسی حداقل ۴۴dp).
- **لبهٔ شناور (Edge handle):** با روشن‌کردن `Start edge handle` یک کپسول باریک و تیره کنار لبهٔ صفحه می‌نشیند؛ آن را بکش (خودش به نزدیک‌ترین لبه می‌چسبد) یا نگه دار تا نوا باز شود. با یک ضربه سه دکمه باز می‌شود:
  - `Mic` — دیکتهٔ آفلاین (فارسی/انگلیسی، تشخیص خودکار زبان) → کپی در کلیپ‌بورد + پیست خودکار اگر Auto-paste روشن باشد
  - `Tr` — ترجمهٔ صوتی آفلاین به زبان انتخاب‌شده در `Translate To`
  - `CC` — روشن/خاموش‌کردن زیرنویس زنده روی یوتیوب
- **زیرنویس زنده (اندروید ۱۰ به بالا):** با اجازهٔ «ضبط صفحه» (MediaProjection) صدای پخش داخلی گوشی (یوتیوب، ویدیو، بازی) را با `AudioPlaybackCapture` می‌گیرد، با VAD کم‌تأخیر (حداکثر ~۱.۶ ثانیه، مکث ~۳۶۰ میلی‌ثانیه، حداقل گفتار ~۴۵۰ میلی‌ثانیه) قطعه‌بندی می‌کند، روی یک صف FIFO با حداکثر ۳ قطعهٔ در انتظار رونویسی و ترجمه می‌کند (beam=1 برای سرعت) و در نوار زیرنویس شناور، وسط‌چین و قابل‌جابه‌جایی (فارسی راست‌به‌چپ با Vazirmatn) نشان می‌دهد. دکمهٔ `×` نوار، ضبط را همان لحظه قطع می‌کند. این قابلیت در هر بار اجرا **خاموش** است و هیچ‌وقت ذخیره نمی‌شود.
- **مدل‌ها (دانلود یک‌باره، حدود ۱۱۰ مگابایت):** دکمهٔ `Download models` مدل‌های گفتار EN/FA + VAD + تشخیص زبان (~۳۶ مگابایت) و بسته‌های ترجمهٔ EN/FA/TR (~۷۵ مگابایت) را از مخازن رسمی (و در صورت نیاز انتشار پشتیبان `models-backup-2026-12` همین مخزن) دانلود، با `GZIPInputStream` باز و در `filesDir/models/` ذخیره می‌کند. مدل اختیاری ترکی (`tr-az.tzf`، ~۳۱ مگابایت) با دکمهٔ جدا دانلود می‌شود. بعد از آن همه‌چیز کاملاً آفلاین است.
- **مجوزها:** میکروفون (لازم برای دیکته و ضبط صدا)، نمایش روی برنامه‌های دیگر (لبهٔ شناور و نوار زیرنویس)، اعلان‌ها، و به‌صورت اختیاری «Nava auto-paste» در دسترس‌پذیری (Accessibility) برای درج خودکار متن در کادر فعال. متن همیشه اول در کلیپ‌بورد کپی می‌شود، پس هیچ‌وقت گم نمی‌شود.
- **تاریخچهٔ ۵ روزه** و انتخاب زبان مقصد (`Persian` / `English` / `Turkish`) در خود برنامه.
- **نکته‌ها:** برنامه‌هایی که محتوای DRM دارند (مثل Netflix یا Spotify) اجازهٔ ضبط صدای پخش را نمی‌دهند؛ زیرنویس زنده روی یوتیوب و بیشتر ویدیوهای معمولی کار می‌کند. در اندروید ۹ و پایین‌تر فقط دیکته و ترجمهٔ لبهٔ شناور در دسترس است.
- **ساخت از سورس:** هستهٔ Rust در `android/nava-core/` با `cargo ndk -t arm64-v8a -o ../app/src/main/jniLibs build --release` و APK در `android/` با `./gradlew assembleRelease` ساخته می‌شود؛ ورک‌فلوی `Build Android` همین کار را خودکار انجام می‌دهد.

## نوا برای اندروید تی‌وی — Nava TV (v1.0.1)

یک اپلیکیشن مستقل و سبک برای تلویزیون‌های اندرویدی (`com.nava.tv`، اندروید ۷ به بالا، بدون هستهٔ Rust، بدون میکروفون و بدون ضبط صدای سیستم) که فقط برای تماشای یوتیوب با زیرنویس ترجمه‌شده روی تلویزیون ساخته شده است. کد آن در پوشهٔ `tv/` همین مخزن است و به کد ویندوز و `android/` دست نمی‌زند.

- **فایل نصب:** APK نسخهٔ ۱.۰.۱ (حدود ۱٫۹ مگابایت) با همان کلید ثابت `CN=Nava` امضا شده است؛ نصب با `adb install NavaTV-v1.0.1.apk` یا از طریق فایل‌منیجر تلویزیون. روی تلویزیون، آیکون و بنر نقره‌ای نوا در ردیف برنامه‌های لانچر تلویزیون دیده می‌شود (`LEANBACK_LAUNCHER`). در نسخهٔ ۱.۰.۱ بنر تلویزیون تمام‌لبه و با رزولوشن ۱۹۲۰×۱۰۸۰ و بدون کادر سیاه است، آیکون هدر داخلی شارپ شد، نتایج جست‌وجو (که در ۱.۰.۰ نامرئی بودند) تمام‌عرض و در فوکوس اول نمایش داده می‌شوند، همهٔ دکمه‌ها بدون بریدگی و زوم بزرگ‌نمایی می‌شوند، انتخابگر زبان جمع‌وجور و قابل‌گسترش شد و دکمهٔ `Check for updates` به `Settings` اضافه شد (تا وقتی مخزن خصوصی است صادقانه پیام می‌دهد).
- **سه راه برای بازکردن ویدیو:** ۱) کارت `SEND FROM PHONE` با کد QR؛ با اسکن آن با دوربین گوشی (روی همان وای‌فای) یک صفحهٔ تیرهٔ فارسی باز می‌شود که لینک یوتیوب را می‌گیرد، زبان را انتخاب می‌کند و با یک دکمه به تلویزیون می‌فرستد (سرور کوچک داخلی فقط وقتی صفحهٔ اصلی در پیش‌زمینه است روشن است و با رفتن به پس‌زمینه خاموش می‌شود). ۲) دکمهٔ `Paste link` با دکمهٔ `Paste from clipboard` و اعتبارسنجی لینک. ۳) جست‌وجوی مستقیم یوتیوب با `Search YouTube` (بدون کلید API، با InnerTube و `ytInitialData`) در یک شبکهٔ کارت‌های تیره با تصویر بندانگشتی، عنوان، کانال و مدت.
- **ترجمهٔ زیرنویس:** زیرنویس‌های خود یوتیوب با زمان‌بندی گرفته و در جمله‌های کوتاه ۱٫۸ تا ۶ ثانیه‌ای ادغام می‌شوند؛ سپس هر خط با زنجیرهٔ آنلاین Google gtx → Google dict → MyMemory → Lingva ترجمه می‌شود و اگر در `Settings` کلید اختیاری جمینای گذاشته شود اول با همان مدل `gemini-3.5-flash-lite` (درخواست‌های دسته‌ای برای زیرنویس) ترجمه می‌شود. پروکسی اختیاری `HTTP / HTTPS / SOCKS5` (و لینک‌های `tg://socks` و `tg://http`) در همان `Settings` است و روی گرفتن زیرنویس، جست‌وجو و ترجمه اعمال می‌شود. زبان مقصد پیش‌فرض فارسی است و فارسی/انگلیسی/ترکی از هدر یا `Settings` عوض می‌شود.
- **پخش‌کننده (D-pad):** ویدیو در WebView تمام‌صفحه با IFrame API از سرور محلی `127.0.0.1` پخش می‌شود (بدون خطای ۱۵۳) و زیرنویس بزرگ `Vazirmatn` در پیل تیرهٔ بومی روی ویدیو می‌نشیند؛ `OK` پخش/توقف، `◀`/`▶` ده ثانیه عقب/جلو، `▲` نمایش خط اصلی زیر ترجمه، `▼` یا `MENU` تغییر اندازهٔ زیرنویس (Small/Medium/Large/XL)، `BACK` خروج. یک نوار پیشرفت باریک و راهنمای کلیدها هم روی صفحه ظاهر و بعد از چند ثانیه خودش محو می‌شود.
- **ادامهٔ آخرین ویدیو:** فقط آخرین نتیجهٔ ترجمه‌شده در `filesDir/youtube/current.json` ذخیره می‌شود و با `Continue last video` بدون ترجمهٔ دوباره پخش می‌شود.
- **ساخت از سورس:** پروژهٔ Gradle مستقل در `tv/` است؛ `cd tv && ./gradlew assembleRelease` (JDK 17 و Android SDK 35). اگر متغیرهای `NAVA_KEYSTORE_*` تنظیم باشند APK با کلید دائمی نوا امضا می‌شود، وگرنه با کلید دیباگ. تست‌های واحد: `./gradlew testDebugUnitTest`.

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
- **ترجمه هم تا جای ممکن محلی است (v1.7.0):** وقتی بسته‌های `tinytranslate` روی دیسک باشند، ترجمهٔ فارسی↔انگلیسی↔ترکی هم روی همان کامپیوتر و بدون اینترنت انجام می‌شود و متن از دستگاه بیرون نمی‌رود.
- **تنها ارتباط‌های شبکه‌ای:**
  ۱. بار اول، دانلود مدل‌های اصلی از مخزن رسمی HuggingFace در `https://huggingface.co/TelegramMessenger/TinyASR` (و مدل اختیاری `tr-az.tzf` وقتی ترکی انتخاب شود).
  ۲. بار اولی که ترجمه (یا زیرنویس زنده) را شروع کنی، دانلود بسته‌های ترجمهٔ محلی از مخزن `dkaraush/tinytranslate` در GitHub Raw (`~75 MB`؛ و اگر در دسترس نبود از انتشار پشتیبان `models-backup-2026-12` همین مخزن) و ذخیره در `%APPDATA%\Nava\models\tinytranslate\`.
  ۳. وقتی دکمه/لینک `Check for updates` را بزنی، یک درخواست HTTPS خواندنی به GitHub Releases API (`api.github.com`) برای مقایسهٔ شمارهٔ نسخه.
  ۴. فقط وقتی موتور محلی در دسترس نباشد یا خطا بدهد و کلید ترجمه را نگه داری (یا زیرنویس زنده روشن باشد و زبان تشخیص‌داده‌شده با `Translate To` یکی نباشد): متن رونویسی‌شده (فقط متن، هرگز صدا) به جمینای (اگر کلید باشد) و سپس زنجیرهٔ سرویس‌های ترجمهٔ عمومی فرستاده می‌شود: `translate.googleapis.com`، `clients5.google.com`، `api.mymemory.translated.net` و نمونه‌های عمومی Lingva مثل `lingva.ml` (همه HTTPS و بدون کلید API). اگر پروکسی اختیاری تنظیم کرده باشی، همین درخواست‌ها از آن مسیر می‌روند. دیکتهٔ معمولی هیچ تماس شبکه‌ای ندارد. زیرنویس زنده هم تا وقتی روشنش نکنی هیچ صدایی را نمی‌خواند و شروع به کار نوا همیشه با زیرنویس خاموش است.
- فایل‌های مدل از مخزن‌های رسمی `TelegramMessenger/TinyASR` (HuggingFace) و `dkaraush/tinytranslate` (GitHub) دریافت می‌شوند و در صورت در دسترس نبودن آن‌ها، نسخهٔ پشتیبان همان فایل‌ها از انتشار `models-backup-2026-12` همین مخزن دانلود می‌شود؛ هیچ باینری از پیش ساخته‌شدهٔ دیگری اجرا نمی‌شود.
- تنها داده‌ای که روی دیسک می‌ماند، تنظیمات و تاریخچهٔ ۵ روزه در `%APPDATA%\Nava\` است. `Clear history` تاریخچه را فوراً پاک می‌کند و موارد قدیمی‌تر از ۵ روز خودکار حذف می‌شوند.
- **بدون دسترسی Administrator:** نوا هیچ سرویس یا درایوری نصب نمی‌کند. تنها تغییر اختیاری در ویندوز، مقدار `Nava` در `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` است که با سوییچ `Start with Windows` نوشته یا حذف می‌شود.
- **سورس باز و قابل بازبینی:** همهٔ کد در همین مخزن است؛ فونت `Vazirmatn` و آیکون هم داخل `assets/` هستند.

## اعتبار و مجوز

- هستهٔ تشخیص گفتار: **tinyasr** از `dkaraush` با مجوز Apache-2.0 — کد آن در `vendor/tinyasr/` همراه این مخزن است.
  https://github.com/dkaraush/tinyasr
- هستهٔ ترجمهٔ محلی: **tinytranslate** از `dkaraush` با مجوز Apache-2.0 — کد آن در `vendor/tinytranslate/` همراه این مخزن است.
  https://github.com/dkaraush/tinytranslate
- مدل‌ها: `TelegramMessenger/TinyASR` در HuggingFace با مجوز Apache-2.0
  https://huggingface.co/TelegramMessenger/TinyASR
- بسته‌های مدل ترجمه: `dkaraush/tinytranslate` در GitHub با مجوز Apache-2.0 (یک نسخهٔ پشتیبان از همان بسته‌ها در انتشار `models-backup-2026-12` همین مخزن نگهداری می‌شود)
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

Nava is a portable Windows dictation app: hold a key, speak, release, and the text is pasted wherever your cursor is. Speech recognition runs entirely on-device with tinyasr (Apache-2.0) in English, Persian and Turkish (plus automatic language detection) — dictation is fully offline and no audio leaves the machine. A separate hold-to-translate hotkey (default Left Ctrl + Left Alt) translates the transcript into Turkish, English or Persian and pastes it: Priority #1 is the on-device tinytranslate engine (Apache-2.0, fully offline once its packs are present, shown as `via Local`), and only if it is unavailable does the text fall back to the optional Gemini key and the public translation chain (Google gtx → Google dict → MyMemory → Lingva); if everything fails the original text stays on the clipboard. An optional proxy is configured from the `Net / AI` chip next to `History` in the header (its own compact view — the main window keeps the same height as v1.4.0; the value is saved as `proxy=` in settings.ini with Save / Clear / Back to Nava; the same view holds the optional Gemini key) and routes translation traffic through HTTP / HTTPS proxies (WinHTTP, optional Basic auth) or SOCKS5 proxies (`socks5://…` and `tg://socks?…` links via the built-in Windows `curl.exe`); the helper line in that view reads exactly: `Supports HTTP / HTTPS / SOCKS5 (e.g. 127.0.0.1:10809). MTProto not supported.` — Telegram MTProto is not supported. The other network calls are the first-run model download from the official HuggingFace repository (`TelegramMessenger/TinyASR`, including the optional Turkish model when selected) and an on-demand GitHub Releases version check. Settings and the 5-day transcript history live in `%APPDATA%\Nava`. No admin rights are required; optional autostart is a per-user `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` value toggled from the UI. v1.5.0 adds **Live System-Audio Subtitles**: a `Live subtitles` switch in the `STATUS` card opens a WASAPI-loopback capture of the system output (transcribed locally, translated with the same `Translate To` chain/proxy when needed, shown in a draggable always-on-top floating subtitle dock — Persian RTL in Vazirmatn, English/Turkish LTR in Segoe UI, `×` closes it). It is **always OFF on every launch** and only persists the dock position (`sub_x`/`sub_y`); no audio is captured until the user clicks the switch. v1.5.1 speeds up the live path ~2–3×: faster VAD chunks (`~2.2s` max continuous speech, `~300ms` silence flush, `~0.55s` minimum speech), the last working translation provider is cached and tried first with `~2.2s` live timeouts, and auto language detection is reused across ~4 chunks instead of every chunk. v1.5.2 makes live subtitles even snappier (`~1.6s` max continuous chunks, `~240ms` silence flush, `~0.45s` minimum speech) and splits transcription and translation into two cooperative threads connected by a small bounded FIFO queue (at most 3 pending sentences), so a slow translation request never drops the next dialogue sentence; only a genuine overflow (> 3 pending) drops the oldest pending sentence, and turning Live subtitles off drains both queues. v1.6.0 adds an **optional user-provided Gemini API key** in the `Net / AI` view (masked `ES_PASSWORD` field, saved as `gemini_key=` in settings.ini, never logged): when set, translation first calls `gemini-3.5-flash-lite` over the same WinHTTP / `curl.exe` proxy route with a strict idiomatic spoken-style prompt (live subtitles also send the last two source lines as context, cleared on stop), shows `via Gemini` in the status line, and falls straight through to the four-provider free chain on any error or timeout. v1.6.1 lowers the continuous-speech cap to `~1.2s` chunks (faster live subtitles), adds a Gemini failure cooldown (`60s` after HTTP 429, `180s` after 400/401/403/404, `20s` after timeout/network/5xx — reset when a key is saved in `Net / AI`, no cooldown for unusable 200 replies), and widens the `Net / AI` header chip to 76 logical px at the same slim height so its label clears the border. v1.7.0 makes **on-device translation Priority #1** for both Speak-to-Translate and live subtitles using **tinytranslate** (Apache-2.0, pure Rust, zero external dependencies, vendored under `vendor/tinytranslate/` alongside the vendored `vendor/tinyasr/`): once its modular model packs (`core` + `en` / `fa` / `tr` in both directions, 10 `.ttpack` files, ~75 MB compressed) are on disk in `%APPDATA%\Nava\models\tinytranslate\`, translation runs fully offline in roughly 50–150 ms and the status line reads `via Local`; the packs are downloaded lazily in the background the first time translation or live subtitles is triggered (with the same optional proxy route — WinHTTP or `curl.exe` for SOCKS5), never blocking startup or offline dictation, and if any pack is missing or the local engine fails the existing chain takes over seamlessly (optional Gemini `gemini-3.5-flash-lite` → Google gtx → Google dict → MyMemory → Lingva). A backup copy of all model packs used by Nava is archived in the `models-backup-2026-12` release of this repository and also serves as the final fallback download URL for both tinyasr and tinytranslate packs. v1.7.1 raises the live chunking window back to `~1.6s` of continuous speech with a `~360ms` silence flush so offline tinytranslate receives fuller sentences and reads more naturally (the same tuning is in Android 1.0.3). v1.8.0 adds the **YouTube Caption Translator & Synced Subtitle Player** on both Windows and Android (`android-v1.1.0`): a `YouTube` chip in the Windows header (a separate view at the same 822 px window height: link field, `Paste`, `Translate`, live progress bar + status, `Open video`, `Save .srt`, `Back to Nava`) and a `YOUTUBE SUBTITLES` card on Android (link field, `Paste`, `Translate`, live progress, `Open video`, `Share .srt`), plus an `ACTION_SEND` text/plain filter so Share → Nava from the YouTube app pre-fills the link. Nava downloads YouTube's own caption track with timestamps straight from the player endpoint (ANDROID innertube client → WEB client → watch-page `ytInitialPlayerResponse`; no `yt-dlp`, browser-like headers, same optional proxy route as the rest of Nava), prefers an existing target-language track (zero-translate), otherwise manual English → auto English → any manual → first track, decodes entities, merges 1–2 s rolling fragments into readable ~1.8–6 s sentences (breaking on sentence punctuation, ~85 chars, >1.2 s gaps, never overlapping) and translates every line with local tinytranslate first (Windows falls back to the existing online chain when local packs are absent). `Open video` serves a generated cinema-style player from a tiny `127.0.0.1` HTTP server (so YouTube's IFrame API gets a real origin/referrer and never hits Error 153) with Vazirmatn, binary-search cue lookup polled every 100 ms, fullscreen, `A-`/`A+`, bilingual `Show original`, and a clear notice for embedding errors 101/150; on Android the page runs in a WebView (`YouTubePlayerActivity`, true-fullscreen `onShowCustomView` support) and drives a native Vazirmatn subtitle pill that stays on top even in fullscreen, with native `Full screen` / `A-` / `A+` / `Original` controls. `Save .srt` writes `Downloads\Nava-<videoId>-<lang>.srt` and reveals it in Explorer; `Share .srt` shares the file through a small read-only provider. **Android (v1.1.0):** adds the YouTube subtitles card, Share → Nava link intake, the synced WebView player with the native fullscreen-ready subtitle pill, and Share .srt. **Android (v1.0.0):** `android/` holds the Kotlin app and a Rust JNI core (`android/nava-core/`) that reuses the same vendored `tinyasr` / `tinytranslate` crates: a slim floating edge handle (Mic dictation, Tr voice translation, CC live subtitles), optional Accessibility auto-paste, a 5-day history, and live subtitles over YouTube via MediaProjection + AudioPlaybackCapture (Android 10+, always off on launch) with a draggable Vazirmatn subtitle bar. **Android (v1.0.3):** the floating edge handle and the subtitle bar now follow device rotation — screen bounds and safe insets (system bars + display cutout) are recomputed in `onConfigurationChanged`, the handle re-snaps to the real screen edge (and a dragged position is re-clamped if the panel is expanded), the subtitle pill stays horizontally centered with a compact frosted look (`#D9111318`, hairline `#33F2ECE1`, 8dp vertical padding, 15.5sp centered Vazirmatn text, small `×`), sized to ~86% of the screen in portrait and capped to ~660dp in landscape; live chunking is raised to 1.6 s max / 360 ms silence flush. Android releases use separate `android-v*` tags with only `Nava.apk` and never replace the Windows Latest release. MIT licensed.
