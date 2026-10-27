# OLUZA Shell
**Complete Project Specification — v0.1**

**Company:** OLUZA Digital  
**Platform:** Windows 10/11  
**Interface Language:** English  
**Development Stack:** Rust + Tauri 2 + React + TypeScript + xterm.js  
**Project Type:** Desktop Terminal & Development Project Manager  
**Status:** Initial MVP Source — Requires Windows Build Testing

---

## 1. Project Overview — فكرة المشروع

OLUZA Shell هو تطبيق سطح مكتب احترافي لنظام ويندوز، يجمع إدارة الطرفيات وجلسات الأوامر والمشاريع البرمجية ومراقبة الموارد والتحكم بالصلاحيات في مكان واحد.

الهدف الأساسي هو توفير بيئة عمل موحدة للمطور، بحيث يستطيع إدارة جميع مشاريعه وتشغيلها وإيقافها ومراقبتها دون الحاجة إلى فتح نوافذ PowerShell متعددة أو كتابة أوامر متكررة لكل مشروع.

التطبيق يستخدم محركات النظام الأصلية مثل PowerShell وCMD، ويضيف فوقها واجهة احترافية ومحرك إدارة مكتوبًا بلغة Rust.

### الوظائف الأساسية

1. Multi-Session Terminal — طرفية متعددة الجلسات.
2. Project Management — إدارة وتشغيل المشاريع.
3. Resource Monitoring — مراقبة موارد النظام والمشاريع.
4. Security & Permissions — التحكم بالصلاحيات والحماية.

---

## 2. Design System — الهوية والتصميم

**التصميم المعتمد: Classic Dark UI**

- الواجهة كاملة باللغة الإنجليزية.
- تصميم كلاسيكي، نظيف وبسيط.
- خلفية كحلية داكنة.
- ألوان زرقاء هادئة للعناصر المحددة والأزرار.
- أخضر للدلالة على حالة التشغيل السليمة.
- نصوص بيضاء ورمادية متوازنة.
- عدم استخدام Glow أو Neon أو Glass Effects.
- عدم استخدام حركات أو مؤثرات بصرية غير ضرورية.
- حدود بسيطة للبطاقات والتبويبات.
- نوافذ متوافقة مع شكل تطبيقات ويندوز.
- أيقونات خطية من مكتبة Lucide.

**الألوان المقترحة:**

- Background: `#090F18`
- Top Bar: `#121D2C`
- Sidebar: `#101A28`
- Terminal: `#080D15`
- Panels: `#152336`
- Primary Blue: `#2387EA`
- Primary Text: `#EAF1F9`
- Secondary Text: `#94A9BE`
- Success: `#30C88A`

الخطوط:

- Interface: Segoe UI
- Terminal: Cascadia Code / Consolas

---

## 3. Main Application Layout

تتكون واجهة البرنامج من ثلاثة أجزاء أساسية.

### A. Top Bar

يحتوي الشريط العلوي على:

- شعار التطبيق واسم `Oluza Shell`.
- التبويبات المفتوحة.
- اسم ونوع كل جلسة.
- زر إغلاق X لكل تبويب.
- زر + لإنشاء جلسة جديدة وتحديد التقسيم.
- أزرار النافذة: Minimize / Maximize / Close.

لا يوجد زر تقسيم منفصل؛ جميع خيارات التقسيم موجودة داخل زر الإضافة.

### B. Sidebar

القائمة الجانبية تحتوي على أيقونات فقط، دون نصوص ثابتة.

ترتيب الأيقونات من الأعلى:

1. Add (+)
2. Terminal
3. Sessions
4. Projects

وفي أسفل القائمة:

5. Settings

عند تحريك الماوس فوق أي أيقونة يظهر اسمها باللغة الإنجليزية.

لا توجد صفحات إضافية في القائمة الجانبية للإصدار الأول.

### C. Main Workspace

تعرض منطقة العمل المحتوى المرتبط بالشاشة الحالية، مع إعطاء Terminal أكبر مساحة ممكنة.

---

## 4. New Session Menu — زر الإضافة

عند الضغط على زر + في الشريط العلوي تظهر قائمة تحتوي على ثلاثة أقسام.

### New Session

اختيار محرك الطرفية:

- PowerShell
- Command Prompt (CMD)

### Permission Mode

اختيار مستوى الصلاحيات:

- User — الوضع الافتراضي.
- Administrator — الوضع المرتفع.

جلسات Administrator تتطلب تنفيذ رفع صلاحيات حقيقي عبر Windows UAC، ولا تعتبر مكتملة في الكود الأولي.

### Split Layout

خيارات تقسيم نافذة الطرفية:

- Single Panel
- Split 2
- Split 4

تُعرض خيارات التقسيم على شكل **أيقونات فقط**، مع Tooltips توضح وظيفة كل أيقونة.

---

## 5. Terminal Screen

الشاشة الأساسية للتطبيق.

### الخصائص

- إنشاء جلسات PowerShell وCMD متعددة.
- تشغيل جلسات مستقلة في الوقت نفسه.
- التنقل بين الجلسات باستخدام Tabs.
- إغلاق جلسة محددة.
- تشغيل الأوامر بصورة تفاعلية حقيقية.
- عرض مخرجات الأوامر وألوانها.
- إدخال الأوامر باستخدام لوحة المفاتيح.
- نسخ ولصق النصوص.
- دعم التمرير داخل Terminal.
- ضبط حجم الطرفية تلقائيًا عند تغير حجم اللوحات.
- دعم تقسيم النافذة إلى قسمين أو أربعة.
- استمرار الجلسات أثناء التنقل بين صفحات التطبيق ما دامت عملياتها نشطة.

### Terminal Split

**Single:** جلسة واحدة بكامل المساحة.

**Split 2:** جلستان مستقلتان في مساحة عمل واحدة.

**Split 4:** أربع جلسات داخل شبكة 2×2.

يمكن توزيع الجلسات النشطة على اللوحات المختلفة. وتظهر لوحة فارغة مع خيار إنشاء جلسة جديدة إن لم يوجد عدد كافٍ من الجلسات.

### Terminal Technology

يستخدم التطبيق:

- xterm.js لعرض الطرفية.
- Rust لإدارة الاتصالات والعمليات.
- Windows ConPTY لإنشاء طرفية حقيقية.
- Tauri Events لنقل المخرجات إلى الواجهة.

---

## 6. Sessions Screen

صفحة مخصصة لإدارة الجلسات المفتوحة.

### المعلومات

كل جلسة تحتوي على:

- Session ID
- Session Name
- Shell Type
- Permission Mode
- Session Status

### العمليات

- New Session
- Open Session
- Close Session
- Switch to Terminal

تستطيع فتح جلسة من هذه الشاشة والعودة مباشرة إلى تبويبها في Terminal.

الميزات اللاحقة المقترحة: إعادة تسمية الجلسات، والبحث، واستعادة الجلسات بعد إعادة تشغيل التطبيق.

---

## 7. Projects Screen

صفحة إدارة المشاريع البرمجية.

الغرض منها تشغيل المشاريع المحلية دون الحاجة إلى الانتقال يدويًا إلى مجلد كل مشروع وتشغيل أوامره.

### Add Project

عند إضافة مشروع جديد، تظهر الحقول:

- Project Name
- Project Directory
- Launch Command
- Shell Type

مثال:

**Project:** OLUZA NetDoctor  
**Directory:** `D:\myprojects2\oluza-netdoctor`  
**Command:** `npm run dev`  
**Shell:** PowerShell

أمر التشغيل هنا مثال ويجب مطابقته لملفات المشروع الفعلية.

### Project Card

تحتوي بطاقة المشروع على:

- اسم المشروع.
- مسار المجلد.
- أمر التشغيل.
- نوع الطرفية.
- حالة المشروع: Running / Stopped.
- أزرار التحكم.

### Project Actions

- Start: تشغيل المشروع.
- Stop: إيقاف المشروع.
- Restart: إعادة تشغيل المشروع.
- Logs: مشاهدة مخرجات التشغيل والأخطاء.
- Edit: تعديل معلومات المشروع.
- Remove: إزالة المشروع من التطبيق دون حذف ملفاته.

### أمثلة المشاريع المستهدفة

- OLUZA NetDoctor
- DEV323 AI Control Center
- Paperclip
- أي مشروع محلي يضيفه المستخدم.

### Project Storage

تُحفظ تعريفات المشاريع محليًا، ويعاد تحميلها عند فتح التطبيق.

يعتمد الكود الأولي على ملف `projects.json` داخل مجلد بيانات التطبيق الخاص بالمستخدم في ويندوز.

---

## 8. Resource Monitoring

وظيفة مراقبة استهلاك الموارد.

### System Monitoring

- CPU Usage
- RAM Usage
- Total RAM
- Process Count

### Project Monitoring

المستهدف عرض:

- Project Name
- PID
- CPU Consumption
- Memory Consumption
- Running Status

المحرك الأولي يستطيع أخذ عينات لاستهلاك العملية الرئيسية للمشروع، لكنه لا يجمع كامل استهلاك العمليات التابعة بعد.

### Data Refresh

تحديث القياسات دوريًا، بفاصل يقارب ثانيتين في الكود الحالي.

### Future Improvements

- Process Tree Monitoring
- GPU Monitoring
- Historical Usage Charts
- Per-Session Resource Usage
- Resource Alerts

مراقبة الموارد تظهر مبدئيًا ضمن صفحة Projects، ولا نحتاج إلى صفحة مستقلة لها في الإصدار الأول.

---

## 9. Security & Permissions

أحد الأجزاء الأساسية للمشروع.

### Standard User

الوضع الافتراضي.

يتم تشغيل جلسات الطرفية بالصلاحيات الحالية لحساب المستخدم في ويندوز، دون رفع تلقائي.

### Administrator

وضع لتشغيل الجلسات بصلاحيات المدير.

يتطلب:

- Windows UAC
- Elevated Process
- Permission Verification
- Secure Process Communication

هذه الميزة مستهدفة للتطوير وليست جاهزة في النسخة الأولية.

### Restricted Mode

وضع أمني مستقبلي يهدف إلى تشغيل بعض الجلسات داخل بيئة مقيدة.

يحتاج إلى آليات عزل يفرضها ويندوز، مثل حسابات محدودة الصلاحيات أو AppContainer حسب متطلبات التوافق.

**مهم:** تحديد مسار العمل وحده لا يمنع PowerShell من الوصول إلى ملفات أخرى. كذلك فإن عرض نافذة تأكيد لا يوفر عزلًا أمنيًا حقيقيًا.

### Security Features

- عدم رفع الصلاحيات تلقائيًا.
- تحديد قدرات الواجهة من خلال Tauri.
- التحقق من مدخلات بعض عمليات الإدارة.
- منع الادعاء بامتلاك صلاحيات Administrator دون رفع حقيقي.
- عرض الحدود الأمنية بوضوح داخل Settings.
- التخزين المحلي دون الحاجة إلى خادم سحابي.

الإصدارات القادمة يمكن أن تضيف سجل تدقيق وسياسات موافقة وعزلًا فعليًا بعد اختبارات أمنية.

---

## 10. Settings Screen

اسم الشاشة:

**Settings & Security**

### Session Permissions

- Standard User Status
- Administrator Support Status
- Sandbox Support Status

### Security Information

عرض توضيحات حول الصلاحيات وحدود الحماية.

### Application Information

- Application Name
- Version
- Language
- Theme
- Local Storage

الإعدادات المستقبلية:

- Terminal Font
- Terminal Font Size
- Default Shell
- Keyboard Shortcuts
- Default Session Behavior
- Security Preferences

---

## 11. Technology Stack

### Rust

المحرك الأساسي للبرنامج.

المسؤوليات:

- إنشاء وإغلاق جلسات Terminal.
- إدارة عمليات المشاريع.
- تشغيل الأوامر.
- مراقبة الموارد.
- التحقق من صلاحيات العمليات.
- التعامل مع Windows APIs.
- تخزين إعدادات المشاريع.

### Tauri 2

إطار بناء تطبيق سطح المكتب.

المسؤوليات:

- تشغيل واجهة البرنامج داخل نافذة ويندوز.
- ربط React مع Rust.
- توفير Tauri IPC وEvents.
- التحكم في النوافذ.
- إعداد حزم التثبيت.
- تطبيق قيود الوصول الخاصة بواجهة التطبيق.

### React

المسؤول عن بناء واجهات التطبيق:

- Top Bar
- Sidebar
- Terminal Tabs
- Sessions Screen
- Projects Screen
- Settings Screen
- Dialogs
- Menus

### TypeScript

لغة تطوير الواجهة مع فحص الأنواع.

تساعد على تقليل الأخطاء وتنظيم الحالات والبيانات.

### xterm.js

مكتبة عرض الطرفية التفاعلية.

تدعم النصوص والألوان والمؤشر والتفاعل مع مخرجات الطرفية.

### Windows ConPTY

طبقة نظام ويندوز لاستضافة جلسات طرفية تفاعلية.

### sysinfo

مكتبة Rust لمراقبة:

- CPU
- RAM
- Processes

### Additional Libraries

- Vite
- Lucide React
- serde / serde_json
- uuid
- portable-pty

---

## 12. System Architecture

```text
OLUZA Shell Desktop
│
├── Frontend
│   ├── Tauri WebView
│   ├── React
│   ├── TypeScript
│   ├── xterm.js
│   └── CSS
│
├── Rust Core
│   ├── Terminal Manager
│   │   └── Windows ConPTY
│   │       ├── PowerShell
│   │       └── CMD
│   │
│   ├── Project Manager
│   │   ├── Start
│   │   ├── Stop
│   │   ├── Restart
│   │   └── Logs
│   │
│   ├── Resource Monitor
│   │   ├── CPU
│   │   ├── RAM
│   │   └── Processes
│   │
│   ├── Permission Controls
│   └── Local Storage
│
└── Windows Operating System
```

---

## 13. Project Structure

```text
oluza-shell-v0.1/
│
├── package.json
├── index.html
├── vite.config.ts
├── tsconfig.json
├── start-dev.ps1
├── README.md
│
├── src/
│   ├── main.tsx
│   ├── App.tsx
│   ├── types.ts
│   ├── styles.css
│   │
│   └── components/
│       └── TerminalView.tsx
│
└── src-tauri/
    ├── Cargo.toml
    ├── build.rs
    ├── tauri.conf.json
    │
    ├── capabilities/
    │   └── default.json
    │
    └── src/
        ├── main.rs
        └── lib.rs
```

المسار المستهدف:

`D:\myprojects2\oluza-shell-v0.1`

---

## 14. Current Development Status

النسخة v0.1 هي مشروع مصدر أولي يحتوي على:

- الواجهة الإنجليزية الداكنة.
- القائمة الجانبية المعتمدة.
- التبويبات وقائمة الإضافة.
- جلسات PowerShell وCMD بمستوى User.
- خيارات التقسيم 1/2/4.
- إدارة جلسات Terminal.
- إدارة المشاريع الأساسية.
- مخرجات تشغيل المشاريع.
- قراءات موارد النظام.
- صفحة Settings & Security.

**لكن لم يثبت بعد نجاح بناء وتشغيل جميع المكونات على جهاز ويندوز.**

### Features Not Yet Completed

- جلسات Administrator الحقيقية.
- Sandbox / Process Isolation.
- Windows Job Objects.
- حفظ سجلات التشغيل بصورة دائمة.
- ضمان استعادة الجلسات بعد إغلاق التطبيق.
- GPU Monitoring.
- WSL Integration.
- اختبارات أداء واستقرار شاملة.
- إصدار تثبيت نهائي تم اختباره.

---

## 15. Development & Build

### Requirements

- Windows 10/11
- Node.js 22
- Rust Stable MSVC
- Cargo
- Microsoft C++ Build Tools
- Windows SDK
- WebView2 Runtime

### Development Commands

```powershell
cd D:\myprojects2\oluza-shell-v0.1

npm install

npm run desktop
```

### Build Installer

```powershell
npm run release
```

ينتج ملف تثبيت ويندوز بعد نجاح بناء Tauri واكتمال المتطلبات.

---

## 16. MVP Acceptance Criteria

تعتبر النسخة الأولية جاهزة للاستخدام عندما:

1. يعمل تطبيق OLUZA Shell على ويندوز.
2. تظهر الواجهة الإنجليزية بالتصميم المعتمد.
3. يمكن فتح عدة جلسات PowerShell وCMD.
4. تعمل التبويبات والتنقل بينها بصورة مستقرة.
5. يعمل التقسيم الفردي والثنائي والرباعي.
6. تظهر الجلسات داخل Sessions.
7. يمكن إضافة مشروع وحفظ إعداداته.
8. يمكن تشغيل المشاريع وإيقافها وإعادة تشغيلها.
9. تظهر سجلات التشغيل.
10. تعمل مراقبة CPU وRAM.
11. لا تُمنح صلاحيات Administrator دون موافقة ويندوز.
12. لا توجد ادعاءات بعزل أمني غير منفذ.
13. يمكن إعادة فتح البرنامج واسترجاع إعدادات المشاريع.
14. يمكن بناء نسخة قابلة للتثبيت بنجاح.

---

## 17. Future Development

بعد استقرار v0.1:

**Priority 1**
- إصلاح أي مشاكل في Terminal وPTY.
- تحسين إدارة العمليات والتبويبات.
- تطوير Administrator Mode.

**Priority 2**
- Windows Job Objects.
- Reliable Process Tree Monitoring.
- Persistent Logs.
- Restricted Sessions مع عزل أمني حقيقي.

**Priority 3**
- GPU Monitoring.
- Custom Terminal Appearance.
- WSL Integration.
- Session Restoration.
- Advanced Performance Charts.

لا تشمل النسخة الأولى مساعد AI أو SSH أو المزامنة السحابية أو إدارة الوكلاء، ويمكن النظر فيها لاحقًا إذا دعت الحاجة.

---

## Final Vision

**OLUZA Shell** تطبيق سطح مكتب محلي، خفيف واحترافي، يعمل كمركز تحكم موحد للمطور على ويندوز.

يقدم تجربة Terminal متعددة الجلسات، وإدارة للمشاريع البرمجية، ومراقبة للموارد، وتحكمًا منظمًا بالصلاحيات، داخل واجهة إنجليزية كلاسيكية ذات تصميم بسيط.

تقوم بنيته على Rust وTauri 2 وReact وTypeScript وxterm.js، مع الاستفادة من قدرات ويندوز الأصلية.

الهدف من الإصدار الأول هو توفير برنامج عملي مستقر يمكن الاعتماد عليه يوميًا في تطوير مشاريع OLUZA، ثم توسيعه تدريجيًا دون التضحية بالأداء أو الأمان أو بساطة الواجهة.