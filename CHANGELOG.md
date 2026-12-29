# Changelog

Built from the verification records in `docs/`. Newest first.

## 1.18.0

A page for each of your servers.

- **Manage a server.** On the Hosts page, **Manage** opens a server's own page, over the SSH connection you already have. Nothing is installed on the server.
- **Problems first.** Failed services, unhealthy containers, nearly full disks and memory, and a needed reboot are at the top. Services and containers have a button to their details.
- **Live numbers.** CPU, memory and network refresh every three seconds, with a chart of the last ten minutes. Disks, uptime, load and last logins are there too.
- **Details of each service and container**: its state, memory, restarts and last log lines, with start at boot for a service and the restart policy for a container.
- **Follow a log as it is written**, pause it and search its lines.
- **Services, Docker, processes, ports and logs**, each in its own tab. Ports show which ones listen beyond the server itself.
- **Watching only, until you say so.** Turn on control for one server to start, stop and restart its services and containers. Each time, you see the exact command and confirm it.
- **What it never does.** It never keeps or sends a password. If the server asks for one for `sudo`, the command is copied for you to finish in the terminal. SSH, network, VPN and firewall services are changed from a terminal only, so one press can't lock you out. AI agents and phones can't use this page.
- **What it needs.** A Linux server and an SSH key; the key button on the host's card makes one. Services and logs need systemd.

### First install

Windows SmartScreen may warn the first time you run the installer, because the app isn't code-signed yet. Choose **More info**, then **Run anyway**. To check your download, run `Get-FileHash <installer>.exe -Algorithm SHA256` in PowerShell and compare the result with the SHA-256 listed in the release notes. If they differ, don't run it.

### الإصدار 1.18.0

صفحة لكل خادم من خوادمك.

- **إدارة الخادم.** زر **إدارة** في صفحة الخوادم يفتح صفحة خاصة بالخادم عبر اتصال SSH الموجود عندك، ولا يُثبَّت شيء على الخادم.
- **المشاكل أولًا.** تظهر في الأعلى الخدمات الفاشلة والحاويات غير السليمة والأقراص والذاكرة شبه الممتلئة والحاجة إلى إعادة التشغيل، ولكل خدمة أو حاوية زر يفتح تفاصيلها.
- **أرقام مباشرة.** يتحدّث المعالج والذاكرة والشبكة كل ثلاث ثوانٍ مع رسم لآخر عشر دقائق، ومعها الأقراص ومدة التشغيل والحِمل وآخر عمليات الدخول.
- **تفاصيل كل خدمة وحاوية**: حالتها وذاكرتها ومرات إعادة تشغيلها وآخر أسطر سجلها، مع التشغيل عند الإقلاع للخدمة وسياسة إعادة التشغيل للحاوية.
- **متابعة السجل لحظة كتابته**، مع إيقافه مؤقتًا والبحث في أسطره.
- **الخدمات وDocker والعمليات والمنافذ والسجلات.** وتوضّح المنافذ أيها مفتوح من خارج الخادم.
- **مراقبة فقط حتى تقرر أنت.** فعّل التحكم لخادم بعينه لتشغّل خدماته وحاوياته وتوقفها وتعيد تشغيلها. وفي كل مرة ترى الأمر نفسه وتؤكده.
- **ما لا تفعله أبدًا.** لا تحفظ كلمة سر ولا ترسلها. وإذا طلبها الخادم لأجل `sudo` يُنسخ الأمر لتكمله في الطرفية. وخدمات SSH والشبكة وVPN والجدار الناري لا تُغيَّر إلا من الطرفية، حتى لا تقفل ضغطةٌ واحدة الخادم عليك. ولا يصل وكلاء الذكاء الاصطناعي ولا الهاتف إلى هذه الصفحة.
- **ما تحتاجه.** خادم Linux ومفتاح SSH، وزر المفتاح على بطاقة الخادم ينشئه لك. وتحتاج الخدمات والسجلات إلى systemd.

### التثبيت الأول

قد يحذّرك Windows SmartScreen عند تشغيل المثبّت أول مرة لأن التطبيق غير موقَّع رقميًا بعد. اختر **مزيد من المعلومات** ثم **تشغيل على أي حال**. وللتحقق من التنزيل نفّذ في PowerShell الأمر `Get-FileHash <installer>.exe -Algorithm SHA256` وقارن الناتج بقيمة SHA-256 المذكورة في ملاحظات الإصدار. إذا اختلفتا فلا تشغّل الملف.

## 1.17.0

Clearer usage meters, and a calmer window.

- **Meters that warm up.** The CPU, GPU and memory meters start white and shift gradually through orange to red at 95%. In the light theme, dark ink stands in for white.
- **Health is now Performance**, with a new icon. The computer's CPU, memory and process count moved there from the Projects page. Each project's own figures stay on its card.
- **Hardware status in the bottom bar** can be shown or hidden in Settings → Appearance. The switch was in the Terminal section under another name; your choice is kept.
- **A clearer Changes button.** It now has its name beside the icon and an outline.
- **The agents board is hidden for now**, and so are its page and the agents button beside the tabs. Your tasks and their folders stay on this PC. Agent notifications, connecting agents and answering them from the phone work as before.

### First install

Windows SmartScreen may warn the first time you run the installer, because the app isn't code-signed yet. Choose **More info**, then **Run anyway**. To check your download, run `Get-FileHash <installer>.exe -Algorithm SHA256` in PowerShell and compare the result with the SHA-256 listed in the release notes. If they differ, don't run it.

### الإصدار 1.17.0

مقاييس أوضح ونافذة أهدأ.

- **مقاييس بلون متدرّج.** تبدأ مؤشرات المعالج ومعالج الرسوميات والذاكرة بالأبيض، ثم تتدرّج إلى البرتقالي فالأحمر عند 95%. وفي المظهر الفاتح يحل اللون الداكن محل الأبيض ليبقى ظاهرًا.
- **صفحة الصحة صارت «الأداء»** بأيقونة جديدة. وانتقلت إليها من صفحة المشاريع مقاييس الجهاز: المعالج والذاكرة وعدد العمليات. أما أرقام كل مشروع فباقية على بطاقته.
- **حالة العتاد في الشريط الأسفل** يمكن إظهارها أو إخفاؤها من الإعدادات ← المظهر. كان الخيار في قسم الطرفية باسم آخر، واختيارك السابق محفوظ.
- **زر التعديلات أوضح.** صار اسمه مكتوبًا بجانب الأيقونة وله إطار.
- **لوحة الوكلاء مخفية مؤقتًا**، ومعها صفحتها وزر الوكلاء بجانب التبويبات. تبقى مهامك ومجلداتها على هذا الجهاز. وتعمل إشعارات الوكلاء وربطهم والرد عليهم من الهاتف كما كانت.

### التثبيت الأول

قد يحذّرك Windows SmartScreen عند تشغيل المثبّت أول مرة لأن التطبيق غير موقَّع رقميًا بعد. اختر **مزيد من المعلومات** ثم **تشغيل على أي حال**. وللتحقق من التنزيل نفّذ في PowerShell الأمر `Get-FileHash <installer>.exe -Algorithm SHA256` وقارن الناتج بقيمة SHA-256 المذكورة في ملاحظات الإصدار. إذا اختلفتا فلا تشغّل الملف.

## 1.16.1

Fixes from a full review of the app. Nothing new to learn.

- **Uploading to a server tells the truth.** When a file fails, you see which one and why, instead of "Upload finished". Before a file on the server is replaced, you are asked: replace, upload the others only, or cancel.
- **Set up Claude Code works again.** Claude Code no longer has the command the button ran. The app now sets its notification channel in `settings.json`, keeps every other line as it was, and saves a copy first.
- **Connecting agents is safer.** Codex's `CODEX_HOME` folder is honoured, a `config.toml` that can't be edited safely is left alone, and a failed connection no longer removes a Claude Code registration that worked.
- **"Allow for 10 minutes" covers one command.** For commands it now means exactly the command you saw, not any command in that tab.
- **Time for Face ID.** The phone has 30 seconds to sign in, not 5, so a slow Face ID no longer drops the connection.
- **You are told when a phone can type.** A notification names the phone when it starts typing into a terminal.
- **Restarting a project that can't start** (its folder is gone, or a secret is missing) shows the reason and leaves it running.
- **Restoring a checkpoint** no longer loses a file whose name changed only in its capitals.
- **More secrets are recognised** when you import a `.env` file: names such as `DB_PASS`, and addresses with a password inside.
- **Honest texts.** Settings, Sessions and Logs now say what is kept: the last output of ordinary tabs, encrypted for your Windows account, unless you turn that off.
- **Lighter with a phone connected**, and a phone that stops reading is dropped after 10 seconds.
- **Security update** for one of the libraries the app is built with.

### First install

Windows SmartScreen may warn the first time you run the installer, because the app isn't code-signed yet. Choose **More info**, then **Run anyway**. To check your download, run `Get-FileHash <installer>.exe -Algorithm SHA256` in PowerShell and compare the result with the SHA-256 listed in the release notes. If they differ, don't run it.

### الإصدار 1.16.1

إصلاحات بعد مراجعة كاملة للتطبيق، دون مزايا جديدة.

- **الرفع إلى الخادم يقول الحقيقة.** إذا فشل ملف تعرف أي ملف ولماذا، بدل عبارة «انتهى الرفع». وقبل استبدال ملف على الخادم يسألك التطبيق: استبدال، أو رفع الملفات الأخرى فقط، أو إلغاء.
- **إعداد Claude Code يعمل من جديد.** الأمر الذي كان يشغّله الزر لم يعد موجودًا في Claude Code. يضبط التطبيق الآن قناة الإشعارات في `settings.json` ويُبقي كل سطر آخر كما هو، ويحفظ نسخة أولًا.
- **ربط الوكلاء أكثر أمانًا.** يُراعى مجلد `CODEX_HOME` الخاص بـ Codex، ويُترك ملف `config.toml` كما هو إذا تعذّر تعديله بأمان، ولم يعد فشل الربط يحذف تسجيلًا سليمًا في Claude Code.
- **«السماح لمدة 10 دقائق» يخص أمرًا واحدًا.** في الأوامر صار يعني الأمر الذي رأيته بالضبط، لا أي أمر في ذلك التبويب.
- **وقت كافٍ لـ Face ID.** أمام الهاتف 30 ثانية لتسجيل الدخول بدل 5، فلا ينقطع الاتصال إذا تأخر Face ID.
- **تعرف متى يستطيع هاتف الكتابة.** يظهر إشعار باسم الهاتف عندما يبدأ الكتابة في طرفية.
- **إعادة تشغيل مشروع لا يمكنه البدء** (مجلده غير موجود أو تنقصه قيمة سرية) تعرض السبب وتتركه يعمل.
- **استرجاع نقطة محفوظة** لم يعد يفقد ملفًا تغيّرت حالة أحرف اسمه فقط.
- **التعرّف على أسرار أكثر** عند استيراد ملف `.env`: أسماء مثل `DB_PASS`، وعناوين تحتوي على كلمة سر.
- **نصوص صادقة.** تذكر الإعدادات والجلسات والسجلات الآن ما يُحفظ فعلًا: آخر إخراج للتبويبات العادية، مشفّرًا لحساب Windows الخاص بك، ما لم توقف ذلك.
- **أخف عند اتصال هاتف**، ويُفصل الهاتف الذي يتوقف عن القراءة بعد 10 ثوانٍ.
- **تحديث أمني** لإحدى المكتبات التي بُني بها التطبيق.

### التثبيت الأول

قد يحذّرك Windows SmartScreen عند تشغيل المثبّت أول مرة لأن التطبيق غير موقَّع رقميًا بعد. اختر **مزيد من المعلومات** ثم **تشغيل على أي حال**. وللتحقق من التنزيل نفّذ في PowerShell الأمر `Get-FileHash <installer>.exe -Algorithm SHA256` وقارن الناتج بقيمة SHA-256 المذكورة في ملاحظات الإصدار. إذا اختلفتا فلا تشغّل الملف.

## 1.16.0

Read the JSON, tokens and times your terminal prints, without pasting them into a website.

- **Quick text tools.** Select a text in the terminal and right-click it. The menu offers the tool that fits: **Format JSON**, **Read JWT**, **Decode Base64** or **Convert Unix time**. You can also open the tools from the command palette and paste a text.
- **JSON** keeps long numbers and repeated keys exactly as they were.
- **JWT** shows the header, the contents and when the token expires. The signature is not checked.
- **Unix time** is read in seconds, milliseconds, microseconds or nanoseconds, and a date gives you its Unix time.
- **Offline.** The text stays on your PC. Nothing is sent.

### First install

Windows SmartScreen may warn the first time you run the installer, because the app isn't code-signed yet. Choose **More info**, then **Run anyway**. To check your download, run `Get-FileHash <installer>.exe -Algorithm SHA256` in PowerShell and compare the result with the SHA-256 listed in the release notes. If they differ, don't run it.

### الإصدار 1.16.0

اقرأ ما تطبعه الطرفية من JSON ورموز وأوقات، دون لصقها في موقع.

- **أدوات نصية سريعة.** حدّد نصًا في الطرفية وانقر عليه بالزر الأيمن، فتعرض القائمة الأداة المناسبة: **تنسيق JSON** أو **قراءة JWT** أو **فك Base64** أو **تحويل وقت Unix**. ويمكنك أيضًا فتح الأدوات من لوحة الأوامر ولصق النص.
- **JSON** تبقى فيه الأرقام الطويلة والمفاتيح المكررة كما هي.
- **JWT** تظهر ترويسته ومحتواه ووقت انتهائه. ولا يُتحقق من التوقيع.
- **وقت Unix** يُقرأ بالثواني أو المللي ثانية أو الميكروثانية أو النانوثانية، ويعطيك التاريخ وقت Unix المقابل له.
- **دون إنترنت.** يبقى النص على جهازك، ولا يُرسل شيء.

### التثبيت الأول

قد يحذّرك Windows SmartScreen عند تشغيل المثبّت أول مرة لأن التطبيق غير موقَّع رقميًا بعد. اختر **مزيد من المعلومات** ثم **تشغيل على أي حال**. وللتحقق من التنزيل نفّذ في PowerShell الأمر `Get-FileHash <installer>.exe -Algorithm SHA256` وقارن الناتج بقيمة SHA-256 المذكورة في ملاحظات الإصدار. إذا اختلفتا فلا تشغّل الملف.

## 1.15.0

Run a project's tests, build or any other script with one press.

- **Project tasks.** The tasks button on a project's card lists every script in its `package.json`, Cargo's commands and the targets of its Makefile. Press one to run it in a tab in the project's folder, with the project's shell and variables.
- **From the command palette.** The tasks of all your projects are there too: type `test`, choose the project and press Enter.
- **The same tab again.** A task runs in the tab it used before when that one is free, so tabs don't pile up.
- **Secret variables are not passed** to a task's tab, so a task that needs one may fail.

### First install

Windows SmartScreen may warn the first time you run the installer, because the app isn't code-signed yet. Choose **More info**, then **Run anyway**. To check your download, run `Get-FileHash <installer>.exe -Algorithm SHA256` in PowerShell and compare the result with the SHA-256 listed in the release notes. If they differ, don't run it.

### الإصدار 1.15.0

شغّل اختبارات المشروع أو بناءه أو أي سكربت فيه بضغطة واحدة.

- **مهام المشروع.** يعرض زر المهام في بطاقة المشروع كل سكربتات `package.json` وأوامر Cargo وأهداف Makefile. اضغط على أي منها ليعمل في تبويب داخل مجلد المشروع، بصدفته ومتغيراته.
- **من لوحة الأوامر.** تجد فيها أيضًا مهام كل مشاريعك: اكتب `test` واختر المشروع ثم اضغط Enter.
- **التبويب نفسه مرة أخرى.** تعمل المهمة في التبويب الذي استخدمته من قبل إن كان فارغًا، فلا تتراكم التبويبات.
- **لا تُمرَّر المتغيرات السرية** إلى تبويب المهمة، فقد تفشل مهمة تحتاج إلى أحدها.

### التثبيت الأول

قد يحذّرك Windows SmartScreen عند تشغيل المثبّت أول مرة لأن التطبيق غير موقَّع رقميًا بعد. اختر **مزيد من المعلومات** ثم **تشغيل على أي حال**. وللتحقق من التنزيل نفّذ في PowerShell الأمر `Get-FileHash <installer>.exe -Algorithm SHA256` وقارن الناتج بقيمة SHA-256 المذكورة في ملاحظات الإصدار. إذا اختلفتا فلا تشغّل الملف.

## 1.14.0

Save the commands you type every day, and run them by name.

- **Saved commands.** A new **Commands** item in the side rail keeps commands with a name. Run one there, or type its name in the command palette. **Save this command…**, beside a command you have just run, saves it too.
- **Values to fill in.** Write `{port}` in a command and the app asks for it each time; `{port=3000}` suggests a value. You see the full line before it runs. `{{port}}` keeps plain braces.
- **For one project, or for any folder.** A project's command runs in a tab in its folder, with its shell and variables, and uses the same tab again when that one is free. Secret variables are not passed. Any other command runs in the tab in view, or in a new tab when that one is busy.
- **SSH tabs.** The command is typed and you press Enter yourself, because the app can't see whether the server is ready for it.
- **Storage.** Commands are saved as plain text on your PC in `commands.json`, so keep passwords out of them. When you remove a project, its commands stay under **Any folder**.

### First install

Windows SmartScreen may warn the first time you run the installer, because the app isn't code-signed yet. Choose **More info**, then **Run anyway**. To check your download, run `Get-FileHash <installer>.exe -Algorithm SHA256` in PowerShell and compare the result with the SHA-256 listed in the release notes. If they differ, don't run it.

### الإصدار 1.14.0

احفظ الأوامر التي تكتبها كل يوم، وشغّلها بأسمائها.

- **الأوامر المحفوظة.** عنصر جديد باسم **الأوامر** في الشريط الجانبي يحفظ الأوامر بأسماء. شغّل الأمر من هناك، أو اكتب اسمه في لوحة الأوامر. ويحفظ زر **حفظ هذا الأمر…** بجانب أي أمر شغّلته للتو ذلك الأمر أيضًا.
- **قيم تملؤها.** اكتب `{port}` في الأمر فيسألك التطبيق عن قيمته كل مرة، واكتب `{port=3000}` لاقتراح قيمة. وترى السطر كاملًا قبل تنفيذه. أما `{{port}}` فيبقي الأقواس العادية.
- **لمشروع واحد أو لأي مجلد.** يعمل أمر المشروع في تبويب داخل مجلده وبصدفته ومتغيراته، ويستخدم التبويب نفسه مرة أخرى إن كان فارغًا. ولا تُمرَّر المتغيرات السرية. ويعمل أي أمر آخر في التبويب المعروض، أو في تبويب جديد إن كان مشغولًا.
- **تبويبات SSH.** يُكتب الأمر وتضغط Enter بنفسك، لأن التطبيق لا يرى هل الخادم جاهز له.
- **الحفظ.** تُحفظ الأوامر نصًا عاديًا على جهازك في `commands.json`، فلا تضع فيها كلمات مرور. وعند إزالة مشروع تبقى أوامره تحت **أي مجلد**.

### التثبيت الأول

قد يحذّرك Windows SmartScreen عند تشغيل المثبّت أول مرة لأن التطبيق غير موقَّع رقميًا بعد. اختر **مزيد من المعلومات** ثم **تشغيل على أي حال**. وللتحقق من التنزيل نفّذ في PowerShell الأمر `Get-FileHash <installer>.exe -Algorithm SHA256` وقارن الناتج بقيمة SHA-256 المذكورة في ملاحظات الإصدار. إذا اختلفتا فلا تشغّل الملف.

## 1.13.0

Answer what Claude Code and Codex ask by themselves, without going to their tab.

- **Agents' own questions, on the PC and the phone.** When an agent you started from the **Agents** page asks for permission to run a command or change a file, the question also opens in a dialog in the app, and on a phone that may answer agents. Allow it once or deny it. **Answer in its tab** takes you there, with the agent's own choices.
- **The whole question.** You see the full command with the options that change how it runs, or every line an edit adds and removes. A question that is too long or has hidden characters stays in the tab, and one that holds a secret value the app knows isn't sent to the phone.
- **More time.** These questions wait 10 minutes. After that, or when you type in the tab, the agent simply asks in its tab as before. No answer is never a yes.
- **Off until you turn it on**, in **Settings → Agent notifications → Answer agents' questions outside their tab**. It applies to tasks you start or continue afterwards. Your Claude Code and Codex settings are not edited by the app; Codex asks you once whether to trust OLUZA Shell's hook, and remembers your answer itself.
- **Limits.** While a question is open here, Codex shows it in its tab only after you choose **Answer in its tab**, type there, or the time runs out; Claude Code shows it in both places. When Claude Code runs in auto mode it decides most things itself and asks less. iShell must be open to show a question.

### First install

Windows SmartScreen may warn the first time you run the installer, because the app isn't code-signed yet. Choose **More info**, then **Run anyway**. To check your download, run `Get-FileHash <installer>.exe -Algorithm SHA256` in PowerShell and compare the result with the SHA-256 listed in the release notes. If they differ, don't run it.

### الإصدار 1.13.0

أجب عمّا يسأله Claude Code وCodex بأنفسهما دون الذهاب إلى تبويبهما.

- **أسئلة الوكلاء نفسها على الكمبيوتر والهاتف.** عندما يطلب وكيل بدأته من صفحة **الوكلاء** إذنًا لتشغيل أمر أو تغيير ملف، يظهر السؤال أيضًا في نافذة داخل التطبيق، وعلى الهاتف المسموح له بالرد على الوكلاء. اسمح به مرة واحدة أو ارفضه. ويأخذك زر **الإجابة في تبويبه** إلى خيارات الوكيل نفسه.
- **السؤال كاملًا.** ترى الأمر كله مع الخيارات التي تغيّر طريقة تشغيله، أو كل سطر يضيفه التعديل أو يحذفه. ويبقى السؤال في التبويب إذا كان طويلًا جدًا أو فيه أحرف مخفية، ولا يُرسل إلى الهاتف إذا احتوى على قيمة سرّية يعرفها التطبيق.
- **وقت أطول.** تنتظر هذه الأسئلة 10 دقائق. بعدها، أو عندما تكتب في التبويب، يسألك الوكيل في تبويبه كالمعتاد. وعدم الرد لا يُعد موافقة أبدًا.
- **متوقف حتى تفعّله** من **الإعدادات ← إشعارات الوكلاء ← الرد على أسئلة الوكلاء خارج تبويباتهم**. ويسري على المهام التي تبدؤها أو تتابعها بعد ذلك. لا يعدّل التطبيق إعدادات Claude Code أو Codex، ويسألك Codex مرة واحدة هل تثق بأداة OLUZA Shell ثم يحفظ جوابك بنفسه.
- **الحدود.** ما دام السؤال مفتوحًا هنا، لا يعرضه Codex في تبويبه إلا إذا اخترت **الإجابة في تبويبه** أو كتبت فيه أو انتهى الوقت، أما Claude Code فيعرضه في المكانين. وعندما يعمل Claude Code في الوضع التلقائي فإنه يقرر معظم الأمور بنفسه ويسأل أقل. ويجب أن يكون iShell مفتوحًا ليعرض السؤال.

### التثبيت الأول

قد يحذّرك Windows SmartScreen عند تشغيل المثبّت أول مرة لأن التطبيق غير موقَّع رقميًا بعد. اختر **مزيد من المعلومات** ثم **تشغيل على أي حال**. وللتحقق من التنزيل نفّذ في PowerShell الأمر `Get-FileHash <installer>.exe -Algorithm SHA256` وقارن الناتج بقيمة SHA-256 المذكورة في ملاحظات الإصدار. إذا اختلفتا فلا تشغّل الملف.

## 1.12.0

Answer an agent's request from your phone.

- **Answer agents from the phone.** When an agent asks to run a command, start or stop a project, free a port or save a checkpoint, a paired phone can show the same request, with the exact command and its folder. Allow it once or deny it, with a new Face ID each time. The dialog on the PC stays open, and the first answer counts.
- **Off until you turn it on.** The switch is separate for each phone, in **Settings → Phone**. It needs an iShell version that supports it.
- **What stays on the PC.** Allowing for 10 minutes or always, and any request that holds a secret value the app knows or hidden characters. Nothing is sent while the app runs as administrator.
- **You are told.** A notification says which phone allowed or denied a request.
- **Limits.** A request waits 60 seconds, and iShell must be open to show it. This covers what agents ask through OLUZA Shell (MCP), not the questions Claude Code or Codex ask in their own tab.

### First install

Windows SmartScreen may warn the first time you run the installer, because the app isn't code-signed yet. Choose **More info**, then **Run anyway**. To check your download, run `Get-FileHash <installer>.exe -Algorithm SHA256` in PowerShell and compare the result with the SHA-256 listed in the release notes. If they differ, don't run it.

### الإصدار 1.12.0

ردّ على طلب الوكيل من هاتفك.

- **الرد على الوكلاء من الهاتف.** عندما يطلب وكيل تشغيل أمر، أو تشغيل مشروع أو إيقافه، أو تحرير منفذ، أو حفظ نقطة استرجاع، يمكن لهاتف مقترن أن يعرض الطلب نفسه مع نص الأمر ومجلده. تسمح به مرة واحدة أو ترفضه، وكل رد يحتاج Face ID جديدًا. وتبقى نافذة الطلب مفتوحة على الكمبيوتر، ويُحتسب أول رد.
- **متوقف حتى تفعّله.** لكل هاتف مفتاح مستقل في **الإعدادات ← الهاتف**. وتحتاج الميزة إلى إصدار من iShell يدعمها.
- **ما يبقى على الكمبيوتر.** السماح لمدة 10 دقائق أو دائمًا، وأي طلب يحتوي على قيمة سرّية يعرفها التطبيق أو على أحرف مخفية. ولا يُرسل شيء عند تشغيل التطبيق كمسؤول.
- **تعرف بما حدث.** يخبرك إشعار باسم الهاتف الذي سمح بالطلب أو رفضه.
- **الحدود.** ينتظر الطلب 60 ثانية، ويجب أن يكون iShell مفتوحًا ليعرضه. تشمل الميزة ما يطلبه الوكلاء عبر OLUZA Shell ‏(MCP)، ولا تشمل ما يسأله Claude Code أو Codex داخل تبويبه.

### التثبيت الأول

قد يحذّرك Windows SmartScreen عند تشغيل المثبّت أول مرة لأن التطبيق غير موقَّع رقميًا بعد. اختر **مزيد من المعلومات** ثم **تشغيل على أي حال**. وللتحقق من التنزيل نفّذ في PowerShell الأمر `Get-FileHash <installer>.exe -Algorithm SHA256` وقارن الناتج بقيمة SHA-256 المذكورة في ملاحظات الإصدار. إذا اختلفتا فلا تشغّل الملف.

## 1.11.0

An Agents page: give Claude Code or Codex several tasks at once, each in its own copy of the code, and merge only what you have reviewed.

- **Agents.** A new **Agents** item in the side rail. Write a task, choose Claude, Codex or both, and each one starts in its own tab and its own copy of the project (a Git worktree on its own branch). Your branch and your files stay as they are while they work.
- **See who needs you.** Tasks stand in three columns: **Needs you**, **Working** and **Ready to review**. For this, turn on agent notifications in Settings. When the app restarts, an unfinished task shows **Stopped** and can be continued.
- **Review, then merge.** See the files an agent changed and their diffs, and whether they conflict with newer work. **Merge** adds everything as one commit to the branch the task started from, with a message you can edit. You can also ask for a change, or ask the agent to settle a conflict. Nothing is pushed to GitHub.
- **Discard and restore.** A discarded task can be restored for 7 days.
- **`.env` files.** A copy has none of the files Git ignores. The app asks once for each project whether to copy its `.env` files.
- **Limits.** At most 4 agents at once, from 1 to 8 in Settings. The page needs Git 2.38 or newer to merge and a local repository with a commit, and it is off while the app runs as administrator.
- **Fix: checkpoints of Git worktrees.** Worktrees of one repository shared a single list of checkpoints, so one could show, or push out, another's. Each has its own list now. Checkpoints saved in a worktree before this version are no longer listed there.
- **Fix: Git hooks.** The app's own Git calls no longer run a repository's hooks.

### First install

Windows SmartScreen may warn the first time you run the installer, because the app isn't code-signed yet. Choose **More info**, then **Run anyway**. To check your download, run `Get-FileHash <installer>.exe -Algorithm SHA256` in PowerShell and compare the result with the SHA-256 listed in the release notes. If they differ, don't run it.

### الإصدار 1.11.0

صفحة للوكلاء: أعطِ Claude Code أو Codex عدة مهام معًا، كل مهمة في نسخة منفصلة من الكود، ولا يُدمج إلا ما راجعته.

- **الوكلاء.** عنصر جديد باسم **الوكلاء** في الشريط الجانبي. اكتب المهمة واختر Claude أو Codex أو الاثنين، فيبدأ كل منهما في تبويب خاص ونسخة خاصة من المشروع (Git worktree على فرع مستقل). ويبقى فرعك وملفاتك كما هي أثناء العمل.
- **من يحتاجك الآن.** تتوزع المهام على ثلاثة أعمدة: **يحتاجك** و**يعمل** و**جاهز للمراجعة**. ويلزم لذلك تفعيل إشعارات الوكلاء من الإعدادات. وبعد إعادة تشغيل التطبيق تظهر المهمة غير المكتملة **متوقفة** ويمكن متابعتها.
- **راجع ثم ادمج.** ترى الملفات التي غيّرها الوكيل وفروقها، وهل تتعارض مع عمل أحدث. يضيف **الدمج** كل شيء في commit واحد إلى الفرع الذي بدأت منه المهمة، برسالة يمكنك تعديلها. ويمكنك طلب تعديل، أو أن تطلب من الوكيل حل التعارض. ولا يُرفع شيء إلى GitHub.
- **التجاهل والاسترجاع.** يمكن استرجاع المهمة المتجاهَلة خلال 7 أيام.
- **ملفات `.env`.** لا تحوي النسخة الملفات التي يتجاهلها Git. ويسألك التطبيق مرة واحدة لكل مشروع هل ينسخ ملفات `.env`.
- **الحدود.** أربعة وكلاء معًا على الأكثر، ويمكن اختيار عدد من 1 إلى 8 في الإعدادات. ويحتاج الدمج إلى Git 2.38 أو أحدث، وتحتاج الصفحة إلى مستودع محلي فيه commit واحد على الأقل، وهي متوقفة عند تشغيل التطبيق كمسؤول.
- **إصلاح: نقاط الاسترجاع في نسخ Git worktree.** كانت نسخ المستودع الواحد تتشارك قائمة واحدة من نقاط الاسترجاع، فقد تعرض إحداها نقاط الأخرى أو تزيحها. صار لكل نسخة قائمتها. ولا تظهر فيها النقاط التي حُفظت قبل هذا الإصدار.
- **إصلاح: خطافات Git.** لم تعد أوامر Git التي يشغلها التطبيق بنفسه تنفّذ خطافات المستودع.

### التثبيت الأول

قد يحذّرك Windows SmartScreen عند تشغيل المثبّت أول مرة لأن التطبيق غير موقَّع رقميًا بعد. اختر **مزيد من المعلومات** ثم **تشغيل على أي حال**. وللتحقق من التنزيل نفّذ في PowerShell الأمر `Get-FileHash <installer>.exe -Algorithm SHA256` وقارن الناتج بقيمة SHA-256 المذكورة في ملاحظات الإصدار. إذا اختلفتا فلا تشغّل الملف.

## 1.10.0

Command blocks and Git changes in the terminal, AI agents that act only with your approval, fuller SSH, readable Arabic, and optional access from a phone.

- **Command blocks.** Each command and its output is one block, with a bar that turns green or red by its result and a time for longer commands. Hover it to copy the command or the output, save it, run it again or copy it as Markdown. Ctrl+Up and Ctrl+Down move between commands. For a failed command, **Ask the agent to explain and fix** puts a request in your agent's tab; you read it and press Enter yourself.
- **Changes and checkpoints.** The **Changes** panel lists the files changed in the tab's Git repository and shows each file's diff. **Checkpoints** are snapshots of the repository's files: one is saved when an agent starts in a local tab, and you can save one by hand. **Restore** brings the files back and saves the current state first, so you can undo it. Files Git ignores are not included.
- **AI agents (MCP).** Claude Code and Codex can see your sessions, projects and ports, and read output. With **Allow actions (with approval)** they can also ask to run a command, start or stop a project, free a port or save a checkpoint. You see exactly what will run, then choose **Deny**, **Allow once**, **Allow for 10 minutes** or, for a command in a folder, **Always allow here**. Both settings are off by default, and agents can't run commands in administrator or SSH tabs.
- **SSH.** The app shows a new host's fingerprint before you trust it, and warns you if a known host's key changes. A key button makes a key for a host. New options keep a session on the server with tmux and forward ports. The files button browses a host over SFTP, to download files, or upload them by dropping them on the window. SFTP needs a key, not a password.
- **Arabic in the terminal.** Arabic and other right-to-left text now appears joined and in the right order. The text you copy and search is unchanged.
- **Links, branches and ports.** Ctrl+click opens web links and files named in the output. Tabs show their Git branch, with a dot for uncommitted changes. **Free a port…** in the command palette stops the program holding a port, after you confirm.
- **Phone access (experimental).** Off by default, in **Settings → Phone**. A phone with the iShell app can pair by QR code over your own network or VPN and see your projects, ports, sessions and health. Watching terminals, typing in them, opening new ones, and controlling projects are separate switches for each phone, all off at first. A connected phone also gets your project alerts. Administrator and SSH sessions are never shown.
- **Copy and paste have changed.** Right-click the terminal to copy or paste. Ctrl+C and Ctrl+V now go to the shell, and updating turns the old setting off once; you can turn it on again in Settings. Ctrl+Shift+C and Ctrl+Shift+V work as before.
- **Security and fixes.** Two security reviews led to stricter checks on links, folders, administrator mode and the release process. `cls` now clears the command marks, and dependencies with known advisories were updated.

### First install

Windows SmartScreen may warn the first time you run the installer, because the app isn't code-signed yet. Choose **More info**, then **Run anyway**. To check your download, run `Get-FileHash <installer>.exe -Algorithm SHA256` in PowerShell and compare the result with the SHA-256 listed in the release notes. If they differ, don't run it.

### الإصدار 1.10.0

كتل للأوامر وتعديلات Git داخل الطرفية، ووكلاء ذكاء اصطناعي لا ينفّذون إلا بموافقتك، وSSH أكمل، وعربية مقروءة، ووصول اختياري من الهاتف.

- **كتل الأوامر.** صار كل أمر مع مخرجاته كتلة واحدة، لها شريط أخضر أو أحمر حسب النتيجة، ومدة للأوامر الأطول. مرّر المؤشر فوقها لنسخ الأمر أو المخرجات أو حفظها أو إعادة التشغيل أو النسخ بصيغة Markdown. وينقلك Ctrl+Up وCtrl+Down بين الأوامر. وعند فشل أمر يضع زر **اطلب من الوكيل الشرح والإصلاح** طلبًا في تبويب وكيلك، فتقرؤه وتضغط Enter بنفسك.
- **التعديلات ونقاط الاسترجاع.** تسرد لوحة **التعديلات** الملفات المتغيرة في مستودع Git الخاص بالتبويب وتعرض فروق كل ملف. و**نقاط الاسترجاع** نسخ من ملفات المستودع: تُحفظ نقطة عندما يبدأ وكيل في تبويب محلي، ويمكنك حفظ نقطة يدويًا. يعيد زر **استرجاع** الملفات ويحفظ الحالة الحالية أولًا، فيمكنك التراجع. ولا تشمل النقاط الملفات التي يتجاهلها Git.
- **وكلاء الذكاء الاصطناعي (MCP).** يستطيع Claude Code وCodex رؤية جلساتك ومشاريعك ومنافذك وقراءة المخرجات. ومع **السماح بالإجراءات (بموافقتك)** يمكنهما أيضًا طلب تشغيل أمر، أو تشغيل مشروع أو إيقافه، أو تحرير منفذ، أو حفظ نقطة استرجاع. ترى ما سيُشغَّل بالضبط ثم تختار **رفض** أو **السماح مرة واحدة** أو **السماح لمدة 10 دقائق** أو، لأمر في مجلد معيّن، **السماح دائمًا هنا**. الإعدادان متوقفان افتراضيًا، ولا يستطيع الوكلاء تشغيل أوامر في تبويبات المسؤول أو SSH.
- **SSH.** يعرض التطبيق بصمة الخادم الجديد قبل أن تثق به، ويحذّرك إذا تغيّر مفتاح خادم معروف. وينشئ زر المفتاح مفتاحًا للخادم. وتُبقي خيارات جديدة الجلسة على الخادم عبر tmux وتحوّل المنافذ. ويتصفح زر الملفات الخادم عبر SFTP لتنزيل الملفات، أو رفعها بإفلاتها على النافذة. ويحتاج SFTP إلى مفتاح لا إلى كلمة مرور.
- **العربية في الطرفية.** يظهر النص العربي وغيره من النصوص المكتوبة من اليمين إلى اليسار متصل الحروف وبالترتيب الصحيح. ولا يتغير النص الذي تنسخه أو تبحث فيه.
- **الروابط والفروع والمنافذ.** يفتح Ctrl+النقر روابط الويب والملفات المذكورة في المخرجات. وتعرض التبويبات فرع Git مع نقطة عند وجود تعديلات غير محفوظة في commit. ويوقف **تحرير منفذ…** في لوحة الأوامر البرنامج الذي يشغل المنفذ بعد تأكيدك.
- **الوصول من الهاتف (تجريبي).** متوقف افتراضيًا، ومكانه **الإعدادات ← الهاتف**. يمكن لهاتف عليه تطبيق iShell الاقتران برمز QR عبر شبكتك أو VPN الخاص بك، ورؤية مشاريعك ومنافذك وجلساتك والصحة. أما مشاهدة الطرفيات والكتابة فيها وفتح طرفيات جديدة والتحكم في المشاريع فمفاتيح منفصلة لكل هاتف، وكلها متوقفة في البداية. ويتلقى الهاتف المتصل تنبيهات مشاريعك أيضًا. ولا تظهر جلسات المسؤول وSSH أبدًا.
- **تغيّر النسخ واللصق.** انقر الطرفية بالزر الأيمن للنسخ أو اللصق. صار Ctrl+C وCtrl+V يصلان إلى الصدفة، ويوقف التحديث الإعداد القديم مرة واحدة، ويمكنك تشغيله من جديد في الإعدادات. ويبقى Ctrl+Shift+C وCtrl+Shift+V كما هما.
- **الأمان والإصلاحات.** أدّت مراجعتان أمنيتان إلى فحوص أشد للروابط والمجلدات ووضع المسؤول وعملية الإصدار. وصار `cls` يمسح علامات الأوامر، وحُدّثت الاعتماديات التي عليها تنبيهات أمنية معروفة.

### التثبيت الأول

قد يحذّرك Windows SmartScreen عند تشغيل المثبّت أول مرة لأن التطبيق غير موقَّع رقميًا بعد. اختر **مزيد من المعلومات** ثم **تشغيل على أي حال**. وللتحقق من التنزيل نفّذ في PowerShell الأمر `Get-FileHash <installer>.exe -Algorithm SHA256` وقارن الناتج بقيمة SHA-256 المذكورة في ملاحظات الإصدار. إذا اختلفتا فلا تشغّل الملف.

## 1.9.0

A Health page that watches the app's own memory, with daily reports kept for 90 days.

- **Health page.** A new **Health** item in the side rail, before Settings. It shows the memory of the app, of its interface (WebView2) and of the programs running in your tabs, with handles and threads. A chart covers the last hour, 24 hours or 7 days. A table lists each tab's memory, process count and biggest process; click a row to switch to that tab. Only numbers are kept, never commands, output or paths.
- **Daily reports, kept for 90 days.** Health keeps one report per day on this PC: uptime, how many times the app started, memory peaks, sessions, and how often something went wrong (crashes, stalls, leak warnings). Days with problems are marked. **Export all reports** saves every report as a .zip file of .json files, so you can attach it to a bug report. Reports older than 90 days are removed.
- **Leak watch.** If the app's memory grows steadily by more than 20 MB per hour over the last day, Health shows a calm warning and a notification, so you can export the data and report it.
- **Free memory.** One button asks the interface to lower its memory use and shows the numbers before and after. **Export CSV** and **Clear history** are there too.
- **Reduce memory while minimized.** New setting, on by default: after two minutes minimized or hidden, the interface lowers its memory use, and returns to normal when you open the window.
- **Restored output.** The output kept from your last run stays above the new shell, and `cls` behaves normally again. The divider above it is always in English.
- **Internal groundwork for Linux.** No change to how Windows works.

### First install

Windows SmartScreen may warn the first time you run the installer, because the app isn't code-signed yet. Choose **More info**, then **Run anyway**. To check your download, run `Get-FileHash <installer>.exe -Algorithm SHA256` in PowerShell and compare the result with the SHA-256 listed in the release notes. If they differ, don't run it.

### الإصدار 1.9.0

صفحة «الصحة» تراقب ذاكرة التطبيق نفسه، مع تقارير يومية تُحفظ 90 يومًا.

- **صفحة الصحة.** عنصر جديد باسم **الصحة** في الشريط الجانبي قبل الإعدادات. يعرض ذاكرة التطبيق وواجهته (WebView2) والبرامج العاملة في تبويباتك، مع المقابض والخيوط. يغطي مخطط آخر ساعة أو 24 ساعة أو 7 أيام. ويسرد جدول ذاكرة كل تبويب وعدد عملياته وأكبر عملية فيه؛ انقر صفًا للانتقال إلى ذلك التبويب. لا تُحفظ إلا الأرقام، ولا تُحفظ الأوامر أو الإخراج أو المسارات أبدًا.
- **تقارير يومية تُحفظ 90 يومًا.** تحتفظ الصحة بتقرير واحد لكل يوم على هذا الجهاز: مدة التشغيل، وعدد مرات بدء التطبيق، وذروات الذاكرة، والجلسات، وعدد مرات حدوث مشكلة (انهيارات وتوقفات وتحذيرات تسرّب). تُوسَم الأيام التي فيها مشكلات. يحفظ **تصدير كل التقارير** كل التقارير في ملف zip من ملفات json لتتمكن من إرفاقه ببلاغ عن خلل. وتُحذف التقارير الأقدم من 90 يومًا.
- **مراقبة التسرّب.** إذا نمت ذاكرة التطبيق باطراد بأكثر من 20 ميغابايت في الساعة خلال آخر يوم، تعرض الصحة تحذيرًا هادئًا وإشعارًا لتتمكن من تصدير البيانات والإبلاغ عنها.
- **تحرير الذاكرة.** زر واحد يطلب من الواجهة خفض استهلاكها للذاكرة ويعرض الأرقام قبل ذلك وبعده. كما يتوفر **تصدير CSV** و**مسح السجل**.
- **تقليل الذاكرة أثناء التصغير.** إعداد جديد مفعّل افتراضيًا: بعد دقيقتين من التصغير أو الإخفاء تخفض الواجهة استهلاكها للذاكرة، وتعود إلى وضعها العادي عند فتح النافذة.
- **الإخراج المستعاد.** يبقى الإخراج المحفوظ من تشغيلك الأخير فوق الصدفة الجديدة، ويعمل `cls` عملًا طبيعيًا من جديد. ويظهر الفاصل فوقه دائمًا بالإنجليزية.
- **تأسيس داخلي لدعم Linux.** دون أي تغيير في طريقة عمل Windows.

### التثبيت الأول

قد يحذّرك Windows SmartScreen عند تشغيل المثبّت أول مرة لأن التطبيق غير موقَّع رقميًا بعد. اختر **مزيد من المعلومات** ثم **تشغيل على أي حال**. وللتحقق من التنزيل نفّذ في PowerShell الأمر `Get-FileHash <installer>.exe -Algorithm SHA256` وقارن الناتج بقيمة SHA-256 المذكورة في ملاحظات الإصدار. إذا اختلفتا فلا تشغّل الملف.

## 1.8.0

A calmer, edge-to-edge terminal, pinned sessions, attention requests, and output that survives a restart.

- **Edge-to-edge terminal.** The panel header and bar are gone. Small floating buttons in the terminal's corner give you **Copy**, **Clear** and **Save output**. The new-session menu (+) lists your shells in a compact list.
- **One coloured dot per tab.** Green for idle or finished (with a soft ring when a long run ended while you were elsewhere), orange and pulsing while it works, red when it needs your input. Group chips show the most urgent dot of their tabs.
- **Pinned sessions.** Pin a session from its tab menu or the command palette and it keeps running after you close OLUZA Shell, then comes back when you open the app again. While the app is closed, an icon in the notification area shows how many run and can open the app or stop them all. Pinning a session with a running command asks first, because its shell restarts.
- **Attention requests.** When a program in a tab asks for your approval, its dot turns red and a chime plays. Open **Settings → Agent notifications** and use **Set up Claude Code** and **Set up Codex**; each button shows exactly what it will change and asks first, and Claude Code and Codex send these signals only after this setup.
- **Output kept across restarts.** Restored tabs show their last output above the new prompt, with a divider that says when it was saved. It is saved encrypted for your Windows account; administrator, SSH and pinned tabs are never saved. You can turn it off in Settings.
- **Search all sessions.** Press **Ctrl+Shift+F** to search the output of every session at once, with plain text or a regular expression, and jump to a match.
- **Save output.** Export a session's output as text (ANSI codes removed) or as a log (ANSI codes kept).
- **Custom keyboard shortcuts.** **Settings → Keyboard shortcuts** lets you change the keys of any app action, or put the default back.
- **New settings.** Prompt colour, copy and paste with Ctrl+C / Ctrl+V, zoom keys (Ctrl + / Ctrl − / Ctrl 0), sounds for attention and for finished programs, and which usage items the status bar shows.
- **About.** A cleaner page with **Third-party licenses**.

### الإصدار 1.8.0

طرفية أهدأ تملأ اللوحة حتى الحواف، وجلسات مثبّتة، وطلبات انتباه، ومخرجات تبقى بعد إعادة التشغيل.

- **طرفية حتى الحواف.** اختفى رأس اللوحة وشريطها. تمنحك أزرار صغيرة عائمة في زاوية الطرفية **نسخ** و**مسح** و**حفظ الإخراج**. وتعرض قائمة الجلسة الجديدة (+) أصداف النظام في قائمة مدمجة.
- **نقطة ملوّنة واحدة لكل تبويب.** خضراء للخامل أو المنتهي (مع حلقة خفيفة إذا انتهى تشغيل طويل وأنت في مكان آخر)، وبرتقالية نابضة أثناء العمل، وحمراء عندما يحتاج إلى إدخالك. وتعرض شارات المجموعات أكثر النقاط إلحاحًا بين تبويباتها.
- **جلسات مثبّتة.** ثبّت جلسة من قائمة تبويبها أو لوحة الأوامر فتبقى تعمل بعد إغلاق OLUZA Shell وتعود عند فتح التطبيق من جديد. وأثناء إغلاق التطبيق تعرض أيقونة في منطقة الإشعارات عدد الجلسات العاملة ويمكنها فتح التطبيق أو إيقافها كلها. وتثبيت جلسة فيها أمر يعمل يسأل أولًا لأن صدفتها تُعاد تشغيلها.
- **طلبات الانتباه.** عندما يطلب برنامج في تبويب موافقتك تتحول نقطته إلى الأحمر وتُسمع نغمة. افتح **الإعدادات ← إشعارات الوكلاء** واستخدم **إعداد Claude Code** و**إعداد Codex**؛ يعرض كل زر ما سيغيّره بالضبط ويسأل أولًا، ولا يرسل Claude Code وCodex هذه الإشارات إلا بعد هذا الإعداد.
- **مخرجات تبقى بعد إعادة التشغيل.** تعرض التبويبات المستعادة آخر مخرجاتها فوق المحث الجديد، مع فاصل يوضح وقت حفظها. تُحفظ مشفّرة لحساب Windows الخاص بك، ولا تُحفظ أبدًا تبويبات المسؤول وSSH والمثبّتة. ويمكنك إيقاف ذلك من الإعدادات.
- **بحث في كل الجلسات.** اضغط **Ctrl+Shift+F** للبحث في مخرجات كل الجلسات معًا، بنص عادي أو بتعبير نمطي، ثم انتقل إلى النتيجة.
- **حفظ الإخراج.** صدّر مخرجات الجلسة كنص (دون رموز ANSI) أو كسجل (مع رموز ANSI).
- **اختصارات لوحة مفاتيح مخصصة.** تتيح **الإعدادات ← اختصارات لوحة المفاتيح** تغيير مفاتيح أي إجراء في التطبيق أو إعادة الافتراضي.
- **إعدادات جديدة.** لون المحث، والنسخ واللصق بـ Ctrl+C / Ctrl+V، ومفاتيح التكبير (Ctrl + / Ctrl − / Ctrl 0)، وأصوات للانتباه ولانتهاء البرامج، وعناصر الاستخدام التي يعرضها شريط الحالة.
- **حول.** صفحة أنظف مع **تراخيص الجهات الخارجية**.

## 1.5.0

SSH hosts and sessions, status marks that follow real activity, and a separate dev build.

- **SSH hosts.** A new **Hosts** page in the side rail keeps your servers: name, user, host, port, identity file, optional jump host and a colour tag. Connect opens a tab that runs Windows' own OpenSSH client (`ssh.exe`), so your keys, ssh-agent, `~/.ssh/config` and `known_hosts` work as in any terminal. Passwords and host-key questions are typed in the terminal; the app never stores or types an SSH password.
- **Add host and import.** The dialog checks every field as you type, including the user name, because these values become command-line arguments. "Import from SSH config" shows the hosts it finds in `~/.ssh/config` with checkboxes before adding anything; your config is never changed. "Copy public key" appears when a matching `.pub` file exists.
- **Connect from anywhere.** The new-session menu (+) lists your hosts under SSH, and the command palette has "Connect to <host>". SSH tabs show a server icon and the host's colour tag.
- **Disconnected and restored sessions.** If a connection fails or drops, the tab keeps its history and shows "Disconnected: <last error> — Reconnect". After a restart, SSH tabs come back not connected with a **Connect** button, so nothing connects by itself. If `ssh.exe` is missing, the app explains how to add "OpenSSH Client" in Windows Optional features.
- **"Waiting for you".** Status marks now follow real activity, so interactive programs are marked correctly. A command that was busy for a while and then goes quiet in a tab you are not looking at gets an amber dot, "Waiting for you".
- **Rail badges.** The session count and the other badges on the side rail now sit on the corner of their own icon and move with it when the rail opens, so they no longer cover the icon.
- **Dev builds are separate (developers).** A debug build uses its own data folder, lock, notifications and Credential Manager entries, shows "OLUZA Shell (Dev)" with a DEV badge, and can run beside the installed app without touching its files. Release builds are unchanged.

### الإصدار 1.5.0

خوادم SSH وجلساته، وعلامات حالة تتبع النشاط الفعلي، ونسخة تطوير منفصلة.

- **خوادم SSH.** صفحة جديدة باسم **الخوادم** في الشريط الجانبي تحفظ خوادمك: الاسم والمستخدم والمضيف والمنفذ وملف الهوية وخادم عبور اختياري ولونًا للتمييز. يفتح «اتصال» تبويبًا يشغّل عميل OpenSSH الخاص بويندوز (`ssh.exe`)، فتعمل مفاتيحك وssh-agent وملف `~/.ssh/config` وملف `known_hosts` كما في أي طرفية. تُكتب كلمات المرور وأسئلة مفتاح الخادم في الطرفية؛ ولا يحفظ التطبيق كلمة مرور SSH ولا يكتبها.
- **إضافة خادم واستيراده.** يتحقق مربع الحوار من كل حقل أثناء الكتابة، ومنها اسم المستخدم، لأن هذه القيم تصبح وسائط لسطر الأوامر. يعرض «استيراد من إعدادات SSH» الخوادم الموجودة في `~/.ssh/config` مع مربعات اختيار قبل إضافة أي شيء، ولا يتغير ملف إعداداتك أبدًا. ويظهر «نسخ المفتاح العام» عند وجود ملف `.pub` مطابق.
- **اتصل من أي مكان.** تعرض قائمة الجلسة الجديدة (+) خوادمك ضمن SSH، وفي لوحة الأوامر «Connect to <host>». تعرض تبويبات SSH أيقونة خادم ولون الخادم.
- **الانقطاع والجلسات المستعادة.** إذا فشل الاتصال أو انقطع يحتفظ التبويب بسجله ويعرض «انقطع الاتصال: <آخر خطأ> — إعادة الاتصال». وبعد إعادة التشغيل تعود تبويبات SSH غير متصلة مع زر **اتصال**، فلا يتصل شيء من تلقاء نفسه. وإذا لم يوجد `ssh.exe` يشرح التطبيق كيفية إضافة «OpenSSH Client» من ميزات ويندوز الاختيارية.
- **«بانتظارك».** صارت علامات الحالة تتبع النشاط الفعلي، فتُعلَّم البرامج التفاعلية بشكل صحيح. والأمر الذي انشغل مدة ثم هدأ في تبويب لا تنظر إليه يحصل على نقطة كهرمانية «بانتظارك».
- **شارات الشريط الجانبي.** صار عدّاد الجلسات وبقية الشارات في الشريط الجانبي على زاوية أيقونتها نفسها وتتحرك معها عند فتح الشريط، فلا تغطي الأيقونة بعد الآن.
- **نسخ التطوير منفصلة (للمطورين).** تستخدم نسخة التصحيح مجلد بيانات وقفلًا وإشعارات وعناصر مدير بيانات الاعتماد خاصة بها، وتعرض «OLUZA Shell (Dev)» مع شارة DEV، وتعمل بجانب التطبيق المثبّت دون لمس ملفاته. أما نسخ الإصدار فلا تتغير.

## 1.4.0

Tab groups, GPU usage in the status bar, and a terminal that recovers when its output stops.

- **English by default.** The app starts in English. Choose Arabic or the Windows language in Settings (Language / اللغة); the choice applies at once.
- **Terminal stall recovery.** If a terminal stops drawing output while its shell keeps running, the app now notices after 5 seconds, releases the shell so it is never held, and shows "Output stopped" with a **Reset terminal** button. Reset redraws the session from its history; the session keeps running. The stall is logged once in diagnostics.
- **Tab groups.** In 2 and 4 panel layouts, tabs form groups the size of the layout. Each group has a numbered, tinted chip. Only the shown group is expanded; the others collapse to a chip with a count. Click a tab or chip to show its group, or use "Go to tab group N" in the palette.
- **GPU usage in the status bar.** Shows the busiest adapter's usage and dedicated memory; other adapters are named in the tooltip. It is hidden when Windows reports no GPU counters.
- **Update notice.** The app checks for updates 15 seconds after start and then every hour, and shows a banner with Update now, What's new and Later. Nothing is installed without asking.
- **Side rail opens on hover.** The rail stays icons only and opens over the content when you hover it or focus inside it. This replaces the 1.3 collapse button.
- **Coloured prompt.** The default PowerShell and Command Prompt prompts show the path in amber. A custom prompt is left alone. Turn it off with "Coloured prompt".
- **GPU rendering is still experimental and off by default.** Its setting note again says it may stop output under heavy load.

### الإصدار 1.4.0

مجموعات التبويبات، واستخدام وحدة الرسوميات في شريط الحالة، وطرفية تتعافى عند توقف مخرجاتها.

- **الإنجليزية افتراضيًا.** يبدأ التطبيق بالإنجليزية. اختر العربية أو لغة ويندوز من الإعدادات (Language / اللغة)؛ ويُطبَّق الاختيار فورًا.
- **التعافي من توقف الطرفية.** إذا توقفت طرفية عن عرض المخرجات بينما يواصل الصدفة عملها، يلاحظ التطبيق ذلك بعد 5 ثوانٍ، ويحرر الصدفة كي لا تبقى معلّقة، ويعرض «Output stopped» مع زر **Reset terminal**. تعيد إعادة التعيين رسم الجلسة من سجلها وتبقى الجلسة تعمل. يُسجَّل التوقف مرة واحدة في التشخيص.
- **مجموعات التبويبات.** في تخطيطات اللوحتين والأربع لوحات تتكوّن المجموعات بحجم التخطيط. لكل مجموعة شارة مرقّمة ملوّنة. تُفتح المجموعة المعروضة فقط وتُطوى البقية إلى شارة مع العدد. انقر تبويبًا أو شارة لعرض مجموعته، أو استخدم «Go to tab group N» من لوحة الأوامر.
- **استخدام وحدة الرسوميات في شريط الحالة.** يعرض استخدام أنشط بطاقة وذاكرتها المخصصة، وتُذكر البطاقات الأخرى في التلميح. يُخفى إذا لم يوفّر ويندوز عدّادات وحدة الرسوميات.
- **إشعار التحديث.** يفحص التطبيق التحديثات بعد 15 ثانية من التشغيل ثم كل ساعة، ويعرض شريطًا فيه Update now وWhat's new وLater. لا يُثبَّت شيء دون سؤالك.
- **الشريط الجانبي يُفتح بالتمرير.** يبقى الشريط أيقونات فقط ويُفتح فوق المحتوى عند تمرير المؤشر عليه أو التركيز داخله. يحل هذا محل زر الطي في 1.3.
- **موجّه أوامر ملوّن.** يعرض موجّها PowerShell وCommand Prompt الافتراضيان المسار بالكهرماني. يُترك الموجّه المخصص كما هو. يمكن إيقافه بخيار «Coloured prompt».
- **العرض بتسريع وحدة الرسوميات ما زال تجريبيًا ومعطّلًا افتراضيًا.** وتقول ملاحظته مجددًا إنه قد يوقف المخرجات تحت الحمل الثقيل.

## 1.3.0

Arabic, light theme, and a clearer view of what each terminal is doing.

- **Arabic interface.** Choose English, Arabic or the Windows language in Settings (Language / اللغة). The whole app, its errors and its notifications switch at once with no restart, and the layout mirrors for right-to-left. Terminal output, paths, commands, ports and versions stay left-to-right.
- **Light theme and terminal colours.** App theme: System, Dark (Ink) or Light (Paper). Terminal colour schemes: Ink, Paper, One Dark, Solarized Dark, Solarized Light and Dracula, or import a Windows Terminal scheme. Changes apply live to open terminals.
- **Command status on tabs.** A tab and its panel header show a spinning ring while a command runs, then a green check or a red cross with the exit code. Only commands over 300 ms show it. It works in PowerShell 5.1 and 7, Git Bash, WSL bash and Command Prompt (which shows a check only). Turn it off with "Show command status on tabs".
- **Collapsible side rail.** Collapse the rail to icons with the button at its top. It is remembered, and a window narrower than 900 px starts collapsed.
- **GPU-accelerated rendering is experimental and off by default.** It can stall a session, so it is now a setting you turn on, marked experimental. When it is off, terminals use the standard renderer.
- **Smoother output.** Fixed a stall when a terminal floods with output, and hidden panels no longer re-lay out on every scroll. A 100 MiB flood keeps its longest frame gap near 34 ms (median of 3 runs; one run hit 2.3 s).

### الإصدار 1.3.0

العربية، والمظهر الفاتح، ورؤية أوضح لما تفعله كل طرفية.

- **واجهة عربية.** اختر الإنجليزية أو العربية أو لغة ويندوز من الإعدادات (Language / اللغة). يتغير التطبيق كله وأخطاؤه وتنبيهاته فورًا دون إعادة تشغيل، وينعكس التخطيط للكتابة من اليمين إلى اليسار. تبقى مخرجات الطرفية والمسارات والأوامر والمنافذ والإصدارات من اليسار إلى اليمين.
- **مظهر فاتح وألوان الطرفية.** مظهر التطبيق: النظام أو الداكن (Ink) أو الفاتح (Paper). ألوان الطرفية: Ink وPaper وOne Dark وSolarized Dark وSolarized Light وDracula، أو استورد نظام ألوان Windows Terminal. تُطبَّق التغييرات فورًا على الطرفيات المفتوحة.
- **حالة الأمر على التبويبات.** يعرض التبويب ورأس اللوحة حلقة دوّارة أثناء تشغيل أمر، ثم علامة صح خضراء أو علامة خطأ حمراء مع رمز الخروج. تظهر فقط للأوامر التي تتجاوز 300 مللي ثانية. تعمل في PowerShell 5.1 و7 وGit Bash وbash في WSL وCommand Prompt (علامة صح فقط). يمكن إيقافها من خيار «إظهار حالة الأمر على التبويبات».
- **شريط جانبي قابل للطي.** اطوِ الشريط إلى أيقونات بالزر في أعلاه. يُحفظ اختيارك، وتبدأ النافذة الأضيق من 900 بكسل مطويّة.
- **العرض بتسريع وحدة الرسوميات تجريبي ومعطّل افتراضيًا.** قد يتسبب في تجمّد جلسة، لذلك أصبح خيارًا تفعّله بنفسك ومعلَّمًا بأنه تجريبي. عند إيقافه تستخدم الطرفيات العارض العادي.
- **مخرجات أسلس.** أُصلح تجمّد الطرفية عند تدفق مخرجات كبيرة، ولم تعد اللوحات المخفية تعيد التخطيط مع كل تمرير. يبقى أطول فاصل بين الإطارات قرابة 34 مللي ثانية عند تدفق 100 ميبي بايت (الوسيط من 3 تشغيلات؛ أحدها بلغ 2.3 ثانية).

## 1.2.0

Start a whole setup at once, and a simpler terminal.

- **Stacks.** Group projects into a stack, such as an API and then the web app, and start them in order. Each project can wait for its port to open, for a setup step to exit with code 0, for a delay, or for nothing. If one fails, the rest are not started and you can stop the ones that did. Stop all runs in reverse order. Stacks have their own section above the projects and commands in the palette.
- **Detected commands.** Choosing a project folder suggests how to run it (npm, pnpm, yarn, bun, Cargo, Docker or Podman Compose, Python, Go, .NET, Make). Click a suggestion to fill the command.
- **Import .env.** Bring variables in from a `.env` file with a preview. Names that look like keys, tokens or passwords are stored as secrets in Credential Manager. Values are never logged.
- **Resizable panels.** Drag the dividers in 2- and 4-panel layouts. Double-click a divider to reset it; use the arrow keys when it is focused. Sizes are remembered.
- **Rename from the panel.** Double-click a session name, or use the right-click menu or the palette.
- **Terminal pages removed.** Back to one terminal view; extra sessions stay as tabs. Your pages are merged into one list on upgrade.

## 1.1.0

A roomier terminal and a clearer picture of your machine.

- **Several terminal pages.** Keep separate groups of terminals and switch between them. A page with one panel keeps new sessions as tabs.
- **About & Updates page.** See your version, check for updates, read what is new, and find the licence and the open-source credits in one place.
- **Live memory use.** The status bar now updates once a second and shows memory as, for example, `11.4 GB · 36%`.
- **Cleaner window.** Double-clicking the title bar maximises or restores the window, the old command bar is gone, and the terminal uses more of the space.

## 1.0.0

No new features. This release is about speed, security, stability and updates.

- **Signed automatic updates.** A daily check at start-up (can be turned off), notes shown before anything is installed, a list of what will stop, and verification against a public key built into the app.
- **Security review.** A written [threat model](docs/security/threat-model.md), property tests for the validators, a review of the IPC surface, and `cargo audit` (a yanked `async-executor` was updated).
- **Soak test.** `npm run soak` loops 10 projects and interactive sessions, and fails on growth in handles, threads or private bytes. Its first run found a leak: the monitor kept one handle open for every project process that ended. Fixed. A 1-hour run shows +0 handles/h, +0 threads/h and +1.6 MiB/h.
- **Performance targets met on a release build:** start to first prompt 1.19 s (limit 1.5 s), working set after 60 s idle 31.7 MiB (limit 150 MiB), longest UI frame gap with 10 sessions flooding 167 ms (limit 200 ms). The 0.4.0 throughput drop was not a regression; see `docs/bench/README.md`.
- **Ready for code signing.** `scripts/sign.ps1` signs with `signtool` when `OLUZA_SIGN_THUMBPRINT` is set. Until then the installer is unsigned.
- A Windows Sandbox config (`scripts/clean-install.wsb`) for clean-install tests.

## 0.4.0

Smarter monitoring.

- Each running project shows its listening TCP ports as links, and a Starting then Ready badge.
- A 10-minute CPU and memory sparkline on each running project.
- Optional Windows notifications per project: an unexpected exit, CPU above a limit for 30 s, memory above a limit. A global switch in Settings. Projects schema 4.
- Tool-owned WSL distributions are hidden from the shell lists by default.
- The monitor uses about 0.08% of the machine with 10 projects.

## 0.3.0

- Versioned `settings.json` and a Terminal section (font size, scrollback, default shell and folder, PowerShell profile switch, restore sessions).
- Detected shells: PowerShell 7, Git Bash and WSL distributions.
- Project environment variables, with secrets kept in Windows Credential Manager. Projects schema 3.
- Sessions follow their folder, rename by double-click, reorder, and come back after a restart.
- Terminal search, Ctrl+click links and a command palette.
- The legacy portable-pty backend was removed.

## 0.2.2

- An own pseudo-console layer on kernel32; each shell starts inside its Job Object, so none runs outside it.
- Waiting on process exit without polling.
- Raw-byte output channels with acknowledgements, so fast output is slowed instead of filling memory. A 100 MiB print is 16% faster in the engine and 53% faster to the last rendered byte; the longest UI frame gap fell to 18.8 ms.
- A lighter monitor that refreshes only the processes in running projects. No console hosts are left behind after 50 sessions.

## 0.2.1

- The engine was split into modules, and models are typed.
- Commands fail with `{ code, message }` errors.
- No `unwrap` or `expect` outside tests; a panic in one thread ends only its own session.
- Commands never block the async runtime, and each project has its own lock.
- A second launch focuses the existing window. `projects.json` is versioned (schema 2) with a backup of the old file.
- A diagnostics log that never holds input, output, commands or paths.
- CI with fmt, clippy, `cargo audit` and `npm audit`.

## 0.2.0

- Every session runs in its own Job Object; Stop, closing the app and even a crash end the whole process tree.
- Whole-tree CPU and memory per project, and a process count.
- Saved project logs with rotation, a run picker and replay.
- Restart on failure with 1 s / 2 s / 4 s backoff and a limit of three.

## 0.1.2

- The frontend was redesigned ("Ink"). The project became a Git repository.
- The smoke test reads the expected version from `package.json`; a screenshot script was added.

## 0.1.1

- The terminal uses the vertical space freed by removing the workspace heading row.
- Per-session Administrator mode for PowerShell and CMD through real UAC, with the process token checked before a session is marked Administrator.
