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

### SHA-256

`OLUZA.Shell_1.9.0_x64-setup.exe`

`247e5f6de1989b6a6438407bc293e3c3b71574068bbb6b2efeeef221c6482b96`

المثبّت `OLUZA.Shell_1.9.0_x64-setup.exe` ← SHA-256: `247e5f6de1989b6a6438407bc293e3c3b71574068bbb6b2efeeef221c6482b96`
