# Changelog

Built from the verification records in `docs/`. Newest first.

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
