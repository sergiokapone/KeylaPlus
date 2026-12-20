// KeylaPlus - портативний перемикач розкладки + виправлення тексту, набраного не в тій розкладці.
// C# 5 (csc з .NET Framework 4). Збірка: build.cmd. Налаштування: KeylaPlus.ini поруч з exe.
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.Drawing.Text;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;
using System.Windows.Automation;
using System.Windows.Forms;
using Microsoft.Win32;

static class P
{
    // ---------- WinAPI ----------
    delegate IntPtr HookProc(int n, IntPtr w, IntPtr l);
    [StructLayout(LayoutKind.Sequential)] struct KBD { public uint vk, scan, flags, time; public IntPtr extra; }
    [StructLayout(LayoutKind.Sequential)] struct MOUSEINPUT { public int dx, dy; public uint data, flags, time; public IntPtr extra; }
    [StructLayout(LayoutKind.Sequential)] struct KEYBDINPUT { public ushort vk, scan; public uint flags, time; public IntPtr extra; }
    [StructLayout(LayoutKind.Explicit)] struct INPUTU { [FieldOffset(0)] public MOUSEINPUT mi; [FieldOffset(0)] public KEYBDINPUT ki; }
    [StructLayout(LayoutKind.Sequential)] struct INPUT { public uint type; public INPUTU u; }
    [StructLayout(LayoutKind.Sequential)] struct RECT { public int l, t, r, b; }
    [StructLayout(LayoutKind.Sequential)] struct GUITHREADINFO { public int cbSize, flags; public IntPtr hwndActive, hwndFocus, hwndCapture, hwndMenuOwner, hwndMoveSize, hwndCaret; public RECT rcCaret; }

    [DllImport("user32.dll", SetLastError = true)] static extern IntPtr SetWindowsHookEx(int id, HookProc p, IntPtr mod, uint thread);
    [DllImport("user32.dll")] static extern IntPtr CallNextHookEx(IntPtr h, int n, IntPtr w, IntPtr l);
    [DllImport("user32.dll")] static extern bool UnhookWindowsHookEx(IntPtr h);
    [DllImport("kernel32.dll")] static extern IntPtr GetModuleHandle(string name);
    [DllImport("user32.dll")] static extern uint SendInput(uint n, INPUT[] inp, int size);
    [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] static extern bool GetGUIThreadInfo(uint thread, ref GUITHREADINFO info);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [DllImport("user32.dll")] static extern IntPtr GetKeyboardLayout(uint thread);
    [DllImport("user32.dll")] static extern int GetKeyboardLayoutList(int n, IntPtr[] list);
    [DllImport("user32.dll")] static extern bool PostMessage(IntPtr h, uint msg, IntPtr w, IntPtr l);
    [DllImport("user32.dll")] static extern short VkKeyScanEx(char c, IntPtr hkl);
    [DllImport("user32.dll")] static extern uint MapVirtualKeyEx(uint code, uint type, IntPtr hkl);
    [DllImport("user32.dll")] static extern int ToUnicodeEx(uint vk, uint scan, byte[] state, [Out, MarshalAs(UnmanagedType.LPWStr)] StringBuilder buf, int len, uint flags, IntPtr hkl);
    [DllImport("user32.dll")] static extern short GetKeyState(int vk);
    [DllImport("user32.dll")] static extern short GetAsyncKeyState(int vk);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr h, StringBuilder s, int max);
    [DllImport("user32.dll")] static extern bool DestroyIcon(IntPtr h);
    [DllImport("kernel32.dll")] static extern IntPtr OpenProcess(uint access, bool inherit, uint pid);
    [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr h);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode)] static extern bool QueryFullProcessImageName(IntPtr h, uint flags, StringBuilder name, ref int size);

    // ---------- Налаштування ----------
    static string Dir = AppDomain.CurrentDomain.BaseDirectory;
    static string IniPath = Path.Combine(Dir, "KeylaPlus.ini");
    static readonly string[] LangCodes = { "EN", "RU", "UA" };
    static readonly int[] LangIds = { 0x409, 0x419, 0x422 };
    static readonly string[] KeyNames = { "", "CapsLock", "LShift", "RShift", "LCtrl", "RCtrl", "LAlt", "RAlt" };
    static readonly string[] OrderPresets = { "EN, UA, RU", "EN, RU, UA", "UA, EN, RU", "UA, RU, EN", "RU, EN, UA", "RU, UA, EN" };
    static string[] LangKey = { "CapsLock", "LShift", "LCtrl" };
    static int[] LangOrder = { 0x409, 0x422, 0x419 }; // пріоритет мов (EN, UA, RU)
    static string ConvertName = "Pause";
    static int CapsLang, TapMs = 700;
    static uint ConvertVk = 0x13; // Pause
    static Dictionary<uint, int> TapMap = new Dictionary<uint, int>(); // vk модифікатора -> мова
    static List<int> Cycle = new List<int>();
    static volatile bool Paused;
    static uint myPid;

    static string LangCode(int id) { int i = Array.IndexOf(LangIds, id); return i >= 0 ? LangCodes[i] : ""; }
    static string OrderText(string sep)
    {
        List<string> l = new List<string>();
        foreach (int id in LangOrder) { string c = LangCode(id); if (c.Length > 0) l.Add(c); }
        return string.Join(sep, l.ToArray());
    }
    static int[] ParseOrder(string s)
    {
        List<int> l = new List<int>();
        if (!string.IsNullOrEmpty(s))
            foreach (string part in s.Split(','))
            {
                int i = Array.IndexOf(LangCodes, part.Trim().ToUpperInvariant());
                if (i >= 0 && !l.Contains(LangIds[i])) l.Add(LangIds[i]);
            }
        foreach (int id in new int[] { 0x409, 0x422, 0x419 }) if (!l.Contains(id)) l.Add(id);
        return l.ToArray();
    }

    static uint NameVk(string n)
    {
        switch (n)
        {
            case "CapsLock": return 0x14;
            case "LShift": return 0xA0; case "RShift": return 0xA1;
            case "LCtrl": return 0xA2; case "RCtrl": return 0xA3;
            case "LAlt": return 0xA4; case "RAlt": return 0xA5;
        }
        return 0;
    }

    static void SaveCfg()
    {
        StringBuilder sb = new StringBuilder();
        sb.Append("; KeylaPlus. Клавіші: CapsLock LShift RShift LCtrl RCtrl LAlt RAlt (порожнє = не використовувати).\r\n[Keys]\r\n");
        for (int i = 0; i < 3; i++) sb.Append(LangCodes[i] + "=" + LangKey[i] + "\r\n");
        sb.Append("; Клавіша виправлення: останнє слово, а якщо його немає - виділений текст.\r\nConvert=" + ConvertName + "\r\n");
        sb.Append("; Автовиправлення слів при пробілі (1 - так, 0 - ні).\r\nAuto=" + (Auto ? 1 : 0) + "\r\n");
        sb.Append("; Виправляти опечатки на найближче слово зі словника (1 - так, 0 - ні).\r\nTypo=" + (TypoFix ? 1 : 0) + "\r\n");
        sb.Append("; Головна мова (EN/RU/UA): у ній не виправляються опечатки, Pause повертає в неї.\r\nMain=" + MainName() + "\r\n");
        sb.Append("; Порядок пріоритету мов для автовиправлення та циклу Pause (наприклад: EN,UA,RU).\r\nLangOrder=" + OrderText(",") + "\r\n");
        sb.Append("; Опції головної мови (1 - так, 0 - ні): MainPause - Pause повертає в головну; MainNoTypo - без опечаткових виправлень у ній; SkipSecure - без автовиправлення в полях пароля і програмах зі списку нижче.\r\nMainPause=" + (MainPause ? 1 : 0) + "\r\nMainNoTypo=" + (MainNoTypo ? 1 : 0) + "\r\nSkipSecure=" + (SkipSecure ? 1 : 0) + "\r\n");
        sb.Append("; Програми (імена процесів), де автовиправлення вимкнене; ручний Pause працює.\r\nNoAutoApps=" + string.Join(",", NoAutoApps) + "\r\n");
        sb.Append("; Програми (імена процесів), у яких мова не перемикається автоматично; клавіші мов і Pause працюють.\r\nNoSwitchApps=" + string.Join(",", NoSwitchApps) + "\r\n");
        sb.Append("; У полях пароля автоматично вмикати головну мову (1 - так, 0 - ні).\r\nPwdSwitch=" + (PwdSwitch ? 1 : 0) + "\r\n");
        sb.Append("; Значок мови в треї: 1 - прапорці, 0 - літери EN/RU/UA.\r\nTrayFlags=" + (TrayFlags ? 1 : 0) + "\r\n");
        sb.Append("; Скільки мс найдовше може тривати \"одиночне\" натискання Shift/Ctrl/Alt.\r\nTapMs=" + TapMs + "\r\n");
        File.WriteAllText(IniPath, sb.ToString(), Encoding.UTF8);
    }

    static void LoadCfg()
    {
        if (!File.Exists(IniPath)) SaveCfg();
        Dictionary<string, string> d = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
        foreach (string line in File.ReadAllLines(IniPath, Encoding.UTF8))
        {
            string s = line.Trim();
            if (s.Length == 0 || s[0] == ';' || s[0] == '[') continue;
            int i = s.IndexOf('=');
            if (i > 0) d[s.Substring(0, i).Trim()] = s.Substring(i + 1).Trim();
        }
        string v;
        for (int i = 0; i < 3; i++) if (d.TryGetValue(LangCodes[i], out v)) LangKey[i] = v;
        int tmVal;
        if (d.TryGetValue("TapMs", out v) && int.TryParse(v, out tmVal) && tmVal > 0) TapMs = tmVal;
        if (d.TryGetValue("Auto", out v)) Auto = (v == "1");
        if (d.TryGetValue("Typo", out v)) TypoFix = (v == "1");
        if (d.TryGetValue("TrayFlags", out v)) TrayFlags = (v == "1");
        if (d.TryGetValue("PwdSwitch", out v)) PwdSwitch = (v == "1");
        if (d.TryGetValue("Main", out v)) { int mi = Array.IndexOf(LangCodes, v.ToUpperInvariant()); if (mi >= 0) MainLang = LangIds[mi]; }
        if (d.TryGetValue("LangOrder", out v)) LangOrder = ParseOrder(v);
        if (d.TryGetValue("MainPause", out v)) MainPause = (v == "1");
        if (d.TryGetValue("MainNoTypo", out v)) MainNoTypo = (v == "1");
        if (d.TryGetValue("SkipSecure", out v)) SkipSecure = (v == "1");
        if (d.TryGetValue("NoAutoApps", out v)) NoAutoApps = ParseApps(v.Split(','));
        if (d.TryGetValue("NoSwitchApps", out v)) NoSwitchApps = ParseApps(v.Split(','));
        if (d.TryGetValue("Convert", out v) && v.Length > 0)
        { try { ConvertVk = (uint)(int)Enum.Parse(typeof(Keys), v, true); ConvertName = v; } catch { } }
        Dictionary<uint, int> newTap = new Dictionary<uint, int>();
        List<int> newCycle = new List<int>();
        int newCaps = 0;
        for (int i = 0; i < 3; i++)
        {
            uint vk = NameVk(LangKey[i]);
            if (vk == 0x14) newCaps = LangIds[i]; else if (vk != 0) newTap[vk] = LangIds[i];
        }
        foreach (int id in LangOrder)
        {
            int idx = Array.IndexOf(LangIds, id);
            if (idx >= 0 && NameVk(LangKey[idx]) != 0 && !newCycle.Contains(id)) newCycle.Add(id);
        }
        TapMap = newTap; CapsLang = newCaps; Cycle = newCycle;
        if (CapsLang != 0 && (GetKeyState(0x14) & 1) != 0) Tap(0x14); // вимкнути вже ввімкнений Caps
    }

    static readonly Font UiFont = new Font("Segoe UI", 8.5f);
    static Form settingsForm, excForm, appsForm;

    static void ShowSettings()
    {
        if (settingsForm != null && !settingsForm.IsDisposed) { settingsForm.Activate(); return; }
        Form f = new Form(); settingsForm = f;
        ToolTip tt = new ToolTip();
        f.Icon = AppIcon(); f.Font = UiFont; f.Text = "Налаштування KeylaPlus"; f.FormBorderStyle = FormBorderStyle.FixedDialog;
        f.StartPosition = FormStartPosition.CenterScreen; f.MaximizeBox = false; f.MinimizeBox = false; f.ClientSize = new Size(360, 444);
        string[] full = { "EN - англійська (США)", "RU - російська", "UA - українська" };
        ComboBox[] cb = new ComboBox[3];
        for (int i = 0; i < 3; i++)
        {
            Label lb = new Label(); lb.Text = full[i]; lb.SetBounds(12, 18 + i * 30, 178, 20); f.Controls.Add(lb);
            cb[i] = new ComboBox(); cb[i].DropDownStyle = ComboBoxStyle.DropDownList; cb[i].SetBounds(196, 14 + i * 30, 150, 24);
            cb[i].Items.AddRange(KeyNames); cb[i].SelectedItem = LangKey[i]; if (cb[i].SelectedIndex < 0) cb[i].SelectedIndex = 0;
            f.Controls.Add(cb[i]);
        }
        Label lc = new Label(); lc.Text = "Виправити текст"; lc.SetBounds(12, 18 + 3 * 30, 178, 20); f.Controls.Add(lc);
        ComboBox cc = new ComboBox(); cc.DropDownStyle = ComboBoxStyle.DropDownList; cc.SetBounds(196, 14 + 3 * 30, 150, 24);
        tt.SetToolTip(cc, "Останнє набране слово, а якщо його немає - виділений текст");
        cc.Items.AddRange(new object[] { "Pause", "Scroll", "F9", "F10", "F11", "F12" });
        if (!string.IsNullOrEmpty(ConvertName) && !cc.Items.Contains(ConvertName)) cc.Items.Add(ConvertName);
        cc.SelectedItem = ConvertName; if (cc.SelectedIndex < 0) cc.SelectedIndex = 0; f.Controls.Add(cc);
        Label lm = new Label(); lm.Text = "Головна мова"; lm.SetBounds(12, 18 + 4 * 30, 178, 20); f.Controls.Add(lm);
        ComboBox cm = new ComboBox(); cm.DropDownStyle = ComboBoxStyle.DropDownList; cm.SetBounds(196, 14 + 4 * 30, 150, 24);
        cm.Items.AddRange(LangCodes); cm.SelectedItem = MainName(); if (cm.SelectedIndex < 0) cm.SelectedIndex = 0; f.Controls.Add(cm);
        Label lo = new Label(); lo.Text = "Порядок мов (пріоритет)"; lo.SetBounds(12, 18 + 5 * 30, 178, 20); f.Controls.Add(lo);
        ComboBox co = new ComboBox(); co.DropDownStyle = ComboBoxStyle.DropDownList; co.SetBounds(196, 14 + 5 * 30, 150, 24);
        co.Items.AddRange(OrderPresets); co.SelectedItem = OrderText(", "); if (co.SelectedIndex < 0) co.SelectedIndex = 0;
        tt.SetToolTip(co, "У якому порядку перевіряються мови при автовиправленні та перемикаються по Pause");
        f.Controls.Add(co);
        Label lt = new Label(); lt.Text = "Тривалість натискання (мс)"; lt.SetBounds(12, 18 + 6 * 30, 178, 20); f.Controls.Add(lt);
        NumericUpDown nt = new NumericUpDown(); nt.Minimum = 100; nt.Maximum = 3000; nt.Increment = 50;
        nt.Value = Math.Max(100, Math.Min(3000, TapMs)); nt.SetBounds(196, 14 + 6 * 30, 150, 24);
        tt.SetToolTip(nt, "Максимальна тривалість одиночного натискання Shift/Ctrl/Alt для перемикання мови (мс)");
        f.Controls.Add(nt);
        CheckBox ca = new CheckBox(); ca.Text = "Автоматично виправляти слово при пробілі"; ca.Checked = Auto; ca.SetBounds(12, 228, 336, 22); f.Controls.Add(ca);
        tt.SetToolTip(ca, "Якщо слово хибне в поточній мові, а в іншій розкладці стає правильним (словники Windows), воно перенабирається саме");
        CheckBox ct = new CheckBox(); ct.Text = "Виправляти опечатки (найближче слово)"; ct.Checked = TypoFix; ct.SetBounds(12, 252, 336, 22); f.Controls.Add(ct);
        tt.SetToolTip(ct, "Слово з опечаткою при пробілі замінюється на найближче зі словника Windows. Слова з великої літери, коротші за 4 літери і винятки не чіпає. Pause відразу після заміни - скасувати й запам'ятати слово.");
        CheckBox c1 = new CheckBox(); c1.Text = "Pause повертає в головну мову"; c1.Checked = MainPause; c1.SetBounds(12, 276, 336, 22); f.Controls.Add(c1);
        CheckBox c2 = new CheckBox(); c2.Text = "Не виправляти опечатки в головній мові"; c2.Checked = MainNoTypo; c2.SetBounds(12, 300, 336, 22); f.Controls.Add(c2);
        CheckBox c3 = new CheckBox(); c3.Text = "Не автовиправляти в полях пароля і терміналах"; c3.Checked = SkipSecure; c3.SetBounds(12, 324, 336, 22); f.Controls.Add(c3);
        CheckBox c4 = new CheckBox(); c4.Text = "Значок мови в треї - прапорці (інакше літери)"; c4.Checked = TrayFlags; c4.SetBounds(12, 348, 336, 22); f.Controls.Add(c4);
        CheckBox c5 = new CheckBox(); c5.Text = "У полях пароля вмикати головну мову"; c5.Checked = PwdSwitch; c5.SetBounds(12, 372, 336, 22); f.Controls.Add(c5);
        tt.SetToolTip(c3, "Поля пароля і програми зі списку «Без автовиправлення» (кнопка «Програми...»). Ручний Pause працює скрізь.");
        Button ex = new Button(); ex.Text = "Винятки..."; ex.SetBounds(12, 406, 78, 28); f.Controls.Add(ex);
        ex.Click += delegate { ShowExceptions(); };
        Button ap = new Button(); ap.Text = "Програми..."; ap.SetBounds(94, 406, 86, 28); f.Controls.Add(ap);
        ap.Click += delegate { ShowApps(0); };
        Button ok = new Button(); ok.Text = "OK"; ok.SetBounds(194, 406, 72, 28); f.Controls.Add(ok);
        Button no = new Button(); no.Text = "Скасувати"; no.SetBounds(270, 406, 78, 28); no.DialogResult = DialogResult.Cancel; f.Controls.Add(no);
        f.CancelButton = no; f.AcceptButton = ok;
        ok.Click += delegate
        {
            List<string> used = new List<string>();
            for (int i = 0; i < 3; i++)
            {
                string s = (string)cb[i].SelectedItem;
                if (s.Length > 0 && used.Contains(s)) { MessageBox.Show("Клавіша " + s + " вказана двічі."); return; }
                used.Add(s);
            }
            for (int i = 0; i < 3; i++) LangKey[i] = (string)cb[i].SelectedItem;
            ConvertName = (string)cc.SelectedItem;
            MainLang = LangIds[cm.SelectedIndex];
            LangOrder = ParseOrder((string)co.SelectedItem);
            TapMs = (int)nt.Value;
            Auto = ca.Checked; TypoFix = ct.Checked; MainPause = c1.Checked; MainNoTypo = c2.Checked; SkipSecure = c3.Checked; TrayFlags = c4.Checked; PwdSwitch = c5.Checked;
            shownLang = -1;
            SaveCfg(); LoadCfg(); UpdateTray(); f.DialogResult = DialogResult.OK;
        };
        f.TopMost = true;
        try { f.ShowDialog(); } finally { tt.Dispose(); f.Dispose(); settingsForm = null; }
    }

    // ---------- Розкладки ----------
    static IntPtr FocusWnd()
    {
        GUITHREADINFO g = new GUITHREADINFO(); g.cbSize = Marshal.SizeOf(typeof(GUITHREADINFO));
        return (GetGUIThreadInfo(0, ref g) && g.hwndFocus != IntPtr.Zero) ? g.hwndFocus : IntPtr.Zero;
    }
    static IntPtr TargetWnd()
    {
        IntPtr fg = GetForegroundWindow();
        IntPtr focus = FocusWnd();
        // Запит зміни мови, надісланий самому діалогу (#32770), ігнорується - треба слати елементу з фокусом
        return focus != IntPtr.Zero ? focus : fg;
    }
    static IntPtr FindHkl(int lang)
    {
        int n = GetKeyboardLayoutList(0, null);
        if (n <= 0) return IntPtr.Zero;
        IntPtr[] a = new IntPtr[n];
        GetKeyboardLayoutList(n, a);
        foreach (IntPtr h in a) if (((long)h & 0xFFFF) == lang) return h;
        return IntPtr.Zero;
    }
    static int LangOfWnd(IntPtr w, IntPtr fallback)
    {
        uint pid; IntPtr hkl = IntPtr.Zero;
        if (w != IntPtr.Zero)
        {
            uint th = GetWindowThreadProcessId(w, out pid);
            if (th != 0) hkl = GetKeyboardLayout(th);
        }
        if (hkl == IntPtr.Zero && fallback != IntPtr.Zero && fallback != w)
        {
            uint th = GetWindowThreadProcessId(fallback, out pid);
            if (th != 0) hkl = GetKeyboardLayout(th);
        }
        return (int)((long)hkl & 0xFFFF);
    }
    static int CurLang()
    {
        return LangOfWnd(TargetWnd(), GetForegroundWindow());
    }
    static void SwitchTo(int lang)
    {
        IntPtr h = FindHkl(lang);
        if (h == IntPtr.Zero) return;
        IntPtr w = TargetWnd();
        if (w == IntPtr.Zero) return;
        PostMessage(w, 0x0050, IntPtr.Zero, h); // WM_INPUTLANGCHANGEREQUEST
        IntPtr fg = GetForegroundWindow();
        if (fg != IntPtr.Zero && fg != w) // запасний варіант: якщо елемент з фокусом не відреагував - надіслати вікну
            ThreadPool.QueueUserWorkItem(delegate { Thread.Sleep(150); try { if (CurLang() != lang) PostMessage(fg, 0x0050, IntPtr.Zero, h); } catch { } });
    }
    static bool SwitchToAndWait(int lang, IntPtr h)
    {
        IntPtr fg = GetForegroundWindow();
        IntPtr focus = FocusWnd();
        IntPtr primary = TargetWnd();
        if (primary == IntPtr.Zero) return false;
        IntPtr alt = (primary == fg) ? focus : fg;
        PostMessage(primary, 0x0050, IntPtr.Zero, h);
        for (int i = 0; i < 20; i++)
        {
            if (CurLang() == lang) return true;
            if (i == 5 && alt != IntPtr.Zero && alt != primary) PostMessage(alt, 0x0050, IntPtr.Zero, h);
            Thread.Sleep(15);
        }
        return CurLang() == lang;
    }
    static int NextLang(int cur)
    {
        List<int> cyc = Cycle;
        if (cyc.Count == 0) return cur;
        int i = cyc.IndexOf(cur);
        return cyc[(i + 1) % cyc.Count];
    }

    // ---------- Надсилання клавіш ----------
    static INPUT KeyIn(ushort vk, ushort scan, bool up, bool useScan, bool ext)
    {
        INPUT i = new INPUT(); i.type = 1;
        i.u.ki.vk = useScan ? (ushort)0 : vk; i.u.ki.scan = scan;
        i.u.ki.flags = (uint)((up ? 2 : 0) | (useScan ? 8 : 0) | (ext ? 1 : 0));
        return i;
    }
    static void Send(List<INPUT> l) { if (l.Count > 0) SendInput((uint)l.Count, l.ToArray(), Marshal.SizeOf(typeof(INPUT))); }
    static void Tap(ushort vk) { List<INPUT> l = new List<INPUT>(); l.Add(KeyIn(vk, 0, false, false, false)); l.Add(KeyIn(vk, 0, true, false, false)); Send(l); }
    static void Combo(ushort mod, ushort vk)
    {
        List<INPUT> l = new List<INPUT>();
        l.Add(KeyIn(mod, 0, false, false, false)); l.Add(KeyIn(vk, 0, false, false, false));
        l.Add(KeyIn(vk, 0, true, false, false)); l.Add(KeyIn(mod, 0, true, false, false));
        Send(l);
    }

    // ---------- Буфер набраних клавіш ----------
    class Rec { public ushort scan; public bool shift; }
    static List<Rec> Buf = new List<Rec>();
    static readonly object BufLock = new object();
    static readonly object ConvertLock = new object();
    static int bufVer;
    static List<int> pauseOrder;
    static int pausePos, pauseVer = -1;
    static int pwdCheckUntil;
    static void BumpPwdCheck() { pwdCheckUntil = Environment.TickCount + 3000; }
    static void BufClear() { lastAuto = null; lastSel = null; lock (BufLock) { Buf.Clear(); bufVer++; pauseOrder = null; } }

    // ---------- Хуки ----------
    static IntPtr hKb, hMs;
    static HookProc kbProc = KbProc, msProc = MsProc;
    static HashSet<uint> down = new HashSet<uint>();
    static HashSet<uint> swallowUp = new HashSet<uint>();
    static uint tapVk; // модифікатор, натиснутий сам по собі (0 - нема)
    static uint tapTime;

    static bool IsShift(uint v) { return v == 0x10 || v == 0xA0 || v == 0xA1; }
    static bool IsCtrl(uint v) { return v == 0x11 || v == 0xA2 || v == 0xA3; }
    static bool IsAlt(uint v) { return v == 0x12 || v == 0xA4 || v == 0xA5; }
    static bool IsWin(uint v) { return v == 0x5B || v == 0x5C; }
    static bool Held(Func<uint, bool> f) { foreach (uint v in down) if (f(v)) return true; return false; }
    static void PruneDown(uint exceptVk)
    {
        if (down.Count == 0) return;
        List<uint> stale = null;
        foreach (uint v in down)
            if (v != exceptVk && !swallowUp.Contains(v) && (GetAsyncKeyState((int)v) & 0x8000) == 0)
            { if (stale == null) stale = new List<uint>(); stale.Add(v); }
        if (stale != null) foreach (uint v in stale) down.Remove(v);
    }

    static IntPtr MsProc(int n, IntPtr w, IntPtr l)
    {
        if (n >= 0 && !Paused)
        {
            int m = (int)w;
            if (m == 0x201 || m == 0x204 || m == 0x207) { tapVk = 0; BufClear(); BumpPwdCheck(); }
        }
        return CallNextHookEx(hMs, n, w, l);
    }

    static IntPtr KbProc(int n, IntPtr w, IntPtr l)
    {
        if (n >= 0 && !Paused)
        {
            KBD k = (KBD)Marshal.PtrToStructure(l, typeof(KBD));
            if ((k.flags & 0x10) == 0) // не наші власні (інжектовані) натискання
            {
                int m = (int)w;
                bool isDown = (m == 0x100 || m == 0x104);
                try { if (Handle(k, isDown)) return (IntPtr)1; } catch { }
            }
        }
        return CallNextHookEx(hKb, n, w, l);
    }

    static bool Handle(KBD k, bool isDown)
    {
        uint vk = k.vk;
        PruneDown(vk);
        if (!isDown)
        {
            down.Remove(vk);
            if (swallowUp.Remove(vk)) return true;
            int lang;
            if (tapVk == vk && down.Count == 0 && unchecked(k.time - tapTime) <= (uint)TapMs && TapMap.TryGetValue(vk, out lang))
            {
                if (IsAlt(vk)) Tap(0xE8); // щоб одиночний Alt не відкрив меню програми
                SwitchTo(lang);
                BufClear();
            }
            tapVk = 0;
            return false;
        }

        bool repeat = down.Contains(vk);

        // CapsLock - перемикає на свою мову і ніколи не вмикає Caps
        if (vk == 0x14 && CapsLang != 0)
        {
            tapVk = 0;
            if (!repeat) { down.Add(vk); SwitchTo(CapsLang); BufClear(); }
            swallowUp.Add(vk);
            return true;
        }

        if (IsShift(vk) || IsCtrl(vk) || IsAlt(vk))
        {
            if (!repeat)
            {
                if ((IsShift(vk) && (Held(IsAlt) || Held(IsCtrl))) || ((IsAlt(vk) || IsCtrl(vk)) && Held(IsShift))) BufClear();
                tapVk = (down.Count == 0) ? vk : 0;
                tapTime = k.time;
                down.Add(vk);
            }
            return false;
        }
        down.Add(vk);
        tapVk = 0;
        if (IsWin(vk)) return false;

        if (vk == ConvertVk && !Held(IsCtrl) && !Held(IsAlt) && !Held(IsWin) && !Held(IsShift))
        {
            swallowUp.Add(vk);
            if (!repeat) { Thread t = new Thread(DoConvert); t.SetApartmentState(ApartmentState.STA); t.IsBackground = true; t.Start(); }
            return true;
        }

        if (Held(IsCtrl) || Held(IsAlt) || Held(IsWin)) { BufClear(); return false; }

        bool shift = Held(IsShift);
        AutoFix prevAuto = lastAuto;
        lastAuto = null;
        lastSel = null;
        if (vk == 0x09 || vk == 0x0D || vk == 0x1B || (vk >= 0x21 && vk <= 0x28)) BumpPwdCheck();
        lock (BufLock)
        {
            if (prevAuto != null && prevAuto.orig != null) { Buf.Clear(); bufVer++; pauseOrder = null; }
            if (vk == 0x08) { if (Buf.Count > 0) { Buf.RemoveAt(Buf.Count - 1); bufVer++; pauseOrder = null; } }
            else if (vk == 0x20)
            {
                if (Buf.Count > 0 && Buf.Count < 80)
                {
                    bool first = Buf[Buf.Count - 1].scan != 0x39;
                    Buf.Add(new Rec { scan = 0x39, shift = false });
                    int ver = ++bufVer; pauseOrder = null;
                    if ((Auto || TypoFix) && first)
                    {
                        List<Rec> snap = new List<Rec>(Buf);
                        Thread t = new Thread(delegate() { AutoCheck(snap, ver); }); t.IsBackground = true; t.Start();
                    }
                }
                else if (Buf.Count >= 80) { Buf.Clear(); bufVer++; pauseOrder = null; }
            }
            else if ((vk >= 0x30 && vk <= 0x5A) || (vk >= 0xBA && vk <= 0xC0) || (vk >= 0xDB && vk <= 0xDF) || vk == 0xE2)
            {
                if (Buf.Count > 0 && Buf[Buf.Count - 1].scan == 0x39) Buf.Clear(); // новий рядок слів
                Buf.Add(new Rec { scan = (ushort)k.scan, shift = shift });
                if (Buf.Count > 80) Buf.RemoveAt(0);
                bufVer++; pauseOrder = null;
            }
            else { Buf.Clear(); bufVer++; pauseOrder = null; }
        }
        return false;
    }

    // ---------- Виправлення ----------
    static List<int> BuildPauseOrder(int start)
    {
        List<int> cyc = Cycle;
        List<int> order = new List<int>();
        order.Add(start);
        if (MainPause && start != MainLang && cyc.Contains(MainLang) && FindHkl(MainLang) != IntPtr.Zero)
            order.Add(MainLang);
        int idx = cyc.IndexOf(start);
        if (idx < 0)
        {
            foreach (int l in cyc) if (!order.Contains(l) && FindHkl(l) != IntPtr.Zero) order.Add(l);
        }
        else
        {
            for (int k = 1; k < cyc.Count; k++)
            {
                int l = cyc[(idx + k) % cyc.Count];
                if (!order.Contains(l) && FindHkl(l) != IntPtr.Zero) order.Add(l);
            }
        }
        return order;
    }

    static void DoConvert()
    {
        try
        {
            if (Cycle.Count < 2) return;
            lock (ConvertLock)
            {
                List<Rec> b; int ver;
                lock (BufLock) { b = new List<Rec>(Buf); ver = bufVer; }
                int cur = CurLang();
                AutoFix la = lastAuto;
                if (b.Count > 0 && la != null && la.orig != null)
                {   // Pause відразу після виправлення опечатки: повернути як було і запам'ятати слово
                    lastAuto = null; AddException(la.word, la.srcLang);
                    List<INPUT> l = new List<INPUT>();
                    for (int i = 0; i < la.newLen; i++) { l.Add(KeyIn(0x08, 0, false, false, false)); l.Add(KeyIn(0x08, 0, true, false, false)); }
                    AppendRecs(l, la.orig); Send(l);
                }
                else if (b.Count > 0 && la != null)
                {   // Pause відразу після автовиправлення: скасувати і запам'ятати слово як виняток
                    lastAuto = null; AddException(la.word, la.srcLang); ConvertTypedTo(b, la.srcLang, -1);
                }
                else if (b.Count > 0) ConvertTyped(b, cur, ver); else ConvertSelection(cur);
            }
        }
        catch { }
    }

    // ---------- Автовиправлення (словники перевірки правопису Windows) ----------
    [ComImport, Guid("8E018A9D-2415-4677-BF08-794EA61F94BB"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface ISpellCheckerFactory
    {
        IntPtr get_SupportedLanguages();
        [return: MarshalAs(UnmanagedType.Bool)] bool IsSupported([MarshalAs(UnmanagedType.LPWStr)] string lang);
        [return: MarshalAs(UnmanagedType.Interface)] ISpellChecker CreateSpellChecker([MarshalAs(UnmanagedType.LPWStr)] string lang);
    }
    [ComImport, Guid("B6FD0B71-E2BC-4653-8D05-F197E412770B"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface ISpellChecker
    {
        [return: MarshalAs(UnmanagedType.LPWStr)] string get_LanguageTag();
        [return: MarshalAs(UnmanagedType.Interface)] IEnumSpellingError Check([MarshalAs(UnmanagedType.LPWStr)] string text);
        [return: MarshalAs(UnmanagedType.Interface)] System.Runtime.InteropServices.ComTypes.IEnumString Suggest([MarshalAs(UnmanagedType.LPWStr)] string word);
    }
    [ComImport, Guid("803E3BD4-2828-4410-8290-418D1D73C762"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IEnumSpellingError { [PreserveSig] int Next([MarshalAs(UnmanagedType.Interface)] out object e); }

    static bool PwdSwitch = true; // у полях пароля вмикати головну мову
    static bool Auto, TypoFix, TrayFlags; // TrayFlags: у треї прапорці (інакше літери)
    static bool MainPause = true, MainNoTypo = true, SkipSecure = true; // опції головної мови
    static int MainLang = 0x409; // головна мова (код, паролі): без опечаткових виправлень, Pause повертає в неї
    static string[] NoAutoApps = "windowsterminal,cmd,powershell,pwsh,conhost,wsl,wslhost,mintty,putty,code,devenv,idea64,pycharm64,clion64,notepad++,sublime_text".Split(',');
    static string MainName() { int i = Array.IndexOf(LangIds, MainLang); return i >= 0 ? LangCodes[i] : "EN"; }
    static List<int> Prio() { List<int> l = new List<int>(Cycle); if (l.Remove(MainLang)) l.Insert(0, MainLang); return l; }
    static string ProcNameByWnd(IntPtr w)
    {
        if (w == IntPtr.Zero) return "";
        uint pid; GetWindowThreadProcessId(w, out pid);
        if (pid == 0) return "";
        IntPtr h = OpenProcess(0x1000, false, pid); // PROCESS_QUERY_LIMITED_INFORMATION
        if (h == IntPtr.Zero) return "";
        try
        {
            StringBuilder sb = new StringBuilder(1024); int n = sb.Capacity;
            return QueryFullProcessImageName(h, 0, sb, ref n) ? AppName(sb.ToString()) : "";
        }
        finally { CloseHandle(h); }
    }
    // Ім'я процесу активного вікна без .exe (для UWP ApplicationFrameHost бере процес вікна у фокусі)
    static string FgProcess()
    {
        string a = ProcNameByWnd(GetForegroundWindow());
        if (a == "applicationframehost") { string b = ProcNameByWnd(FocusWnd()); if (b.Length > 0) return b; }
        return a;
    }
    // "C:\x\Game.exe", "game.exe", "Game" -> "game"
    static string AppName(string s)
    {
        s = s.Trim().Trim('"').ToLowerInvariant();
        s = s.Substring(s.LastIndexOf('\\') + 1);
        return s.EndsWith(".exe") ? s.Substring(0, s.Length - 4) : s;
    }
    static string[] ParseApps(IEnumerable<string> items)
    {
        List<string> l = new List<string>();
        foreach (string x in items) { string a = AppName(x); if (a.Length > 0 && !l.Contains(a)) l.Add(a); }
        return l.ToArray();
    }

    static string[] NoSwitchApps = new string[0]; // тут мова сама не перемикається
    static bool FgNoSwitch() { return NoSwitchApps.Length > 0 && Array.IndexOf(NoSwitchApps, FgProcess()) >= 0; }
    static bool PasswordFocused()
    {
        try { AutomationElement e = AutomationElement.FocusedElement; return e != null && e.Current.IsPassword; }
        catch { return false; }
    }

    // Відстань редагування (вставка/видалення/заміна/перестановка сусідніх)
    static int Dist(string a, string b)
    {
        int[,] d = new int[a.Length + 1, b.Length + 1];
        for (int i = 0; i <= a.Length; i++) d[i, 0] = i;
        for (int j = 0; j <= b.Length; j++) d[0, j] = j;
        for (int i = 1; i <= a.Length; i++)
            for (int j = 1; j <= b.Length; j++)
            {
                int c = a[i - 1] == b[j - 1] ? 0 : 1;
                d[i, j] = Math.Min(Math.Min(d[i - 1, j] + 1, d[i, j - 1] + 1), d[i - 1, j - 1] + c);
                if (i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1]) d[i, j] = Math.Min(d[i, j], d[i - 2, j - 2] + 1);
            }
        return d[a.Length, b.Length];
    }

    static INPUT UniIn(char c, bool up)
    {
        INPUT i = new INPUT(); i.type = 1; i.u.ki.scan = c; i.u.ki.flags = (uint)(4 | (up ? 2 : 0)); return i;
    }

    // Виправлення опечатки: найближче слово зі словника Windows
    static void TypoCheck(ISpellCheckerFactory f, List<Rec> b, int ver, int cur, string src)
    {
        foreach (char c in src) if (!char.IsLetter(c)) return;
        if (src.Length < 4 || char.IsUpper(src[0]) || (MainNoTypo && cur == MainLang)) return;
        string tag = SpellTag(cur); if (tag == null || !f.IsSupported(tag)) return;
        ISpellChecker sc = f.CreateSpellChecker(tag);
        System.Runtime.InteropServices.ComTypes.IEnumString e = null;
        string best = null; int bd = 99; int lim = src.Length >= 7 ? 2 : 1;
        try
        {
            e = sc.Suggest(src);
            string[] a = new string[1];
            for (int i = 0; i < 8 && e.Next(1, a, IntPtr.Zero) == 0; i++)
            {
                string s = a[0];
                if (s.IndexOf(' ') >= 0 || s.IndexOf('-') >= 0) continue;
                int d = Dist(src.ToLowerInvariant(), s.ToLowerInvariant());
                if (d < bd) { bd = d; best = s; }
            }
        }
        finally
        {
            if (e != null) Marshal.ReleaseComObject(e);
            if (sc != null) Marshal.ReleaseComObject(sc);
        }
        if (best == null || bd > lim) { Log("  typo: no close suggestion"); return; }
        lock (ConvertLock)
        {
            lock (BufLock) { if (bufVer != ver) return; }
            Log("  TYPO -> [" + best + "]");
            lastAuto = new AutoFix { srcLang = cur, word = src, orig = new List<Rec>(b), newLen = best.Length + 1 };
            List<INPUT> l = new List<INPUT>();
            for (int i = 0; i < b.Count; i++) { l.Add(KeyIn(0x08, 0, false, false, false)); l.Add(KeyIn(0x08, 0, true, false, false)); }
            foreach (char c in best + " ") { l.Add(UniIn(c, false)); l.Add(UniIn(c, true)); }
            Send(l);
        }
    }

    // Винятки: слова, які автовиправлення не чіпає (Exceptions.txt, по слову в рядку)
    static string ExcPath = Path.Combine(Dir, "Exceptions.txt");
    // Формат: секції [ALL] [EN] [RU] [UA], під ними слова; слова до першої секції = ALL.
    static readonly string[] ExcNames = { "ALL", "EN", "RU", "UA" };
    static readonly int[] ExcIds = { 0, 0x409, 0x419, 0x422 };
    static readonly object ExcLock = new object();
    static Dictionary<int, HashSet<string>> Exc = new Dictionary<int, HashSet<string>>();
    static bool IsException(string w, int lang)
    {
        w = TrimWord(w).ToLowerInvariant(); HashSet<string> h;
        lock (ExcLock)
            return (Exc.TryGetValue(0, out h) && h.Contains(w)) || (Exc.TryGetValue(lang, out h) && h.Contains(w));
    }
    static Dictionary<int, HashSet<string>> ParseExc(string[] lines)
    {
        Dictionary<int, HashSet<string>> d = new Dictionary<int, HashSet<string>>();
        foreach (int id in ExcIds) d[id] = new HashSet<string>();
        int cur = 0;
        foreach (string line in lines)
        {
            string s = line.Trim();
            if (s.Length > 2 && s[0] == '[' && s[s.Length - 1] == ']')
            {
                int i = Array.IndexOf(ExcNames, s.Substring(1, s.Length - 2).ToUpperInvariant());
                if (i >= 0) cur = ExcIds[i];
                continue;
            }
            string w = TrimWord(s).ToLowerInvariant(); if (w.Length > 0) d[cur].Add(w);
        }
        return d;
    }
    static void SaveExc()
    {
        StringBuilder sb = new StringBuilder();
        lock (ExcLock)
        {
            for (int i = 0; i < 4; i++)
            {
                sb.Append("[" + ExcNames[i] + "]\r\n");
                List<string> l = new List<string>(Exc[ExcIds[i]]); l.Sort();
                foreach (string w in l) sb.Append(w + "\r\n");
            }
        }
        File.WriteAllText(ExcPath, sb.ToString(), Encoding.UTF8);
    }
    static void LoadExceptions()
    {
        if (!File.Exists(ExcPath)) File.WriteAllText(ExcPath, "[RU]\r\nеще\r\n", Encoding.UTF8);
        Dictionary<int, HashSet<string>> parsed = ParseExc(File.ReadAllLines(ExcPath, Encoding.UTF8));
        lock (ExcLock) Exc = parsed;
    }
    static void AddException(string w, int lang)
    {
        w = TrimWord(w).ToLowerInvariant();
        if (w.Length == 0) return;
        lock (ExcLock) { if (!Exc.ContainsKey(lang)) return; Exc[lang].Add(w); }
        SaveExc();
    }
    static string TrimWord(string w)
    { return w.Trim(' ', '\t', '.', ',', ';', ':', '!', '?', '"', '\'', '(', ')', '-', '/', '\\', '[', ']', '{', '}', '<', '>', '`', '~'); }

    class AutoFix { public int srcLang; public string word; public List<Rec> orig; public int newLen; }
    static AutoFix lastAuto; // останнє автовиправлення, ще не "підтверджене" подальшим набором

    static void ShowExceptions()
    {
        if (excForm != null && !excForm.IsDisposed) { excForm.Activate(); return; }
        Form f = new Form(); excForm = f;
        f.Icon = AppIcon(); f.Font = UiFont; f.Text = "Винятки автовиправлення"; f.StartPosition = FormStartPosition.CenterScreen;
        f.ClientSize = new Size(300, 360); f.FormBorderStyle = FormBorderStyle.FixedDialog; f.MaximizeBox = false; f.MinimizeBox = false;
        Label lb = new Label(); lb.Text = "Слова, які не чіпати (по одному в рядку).\r\nМова - у якій розкладці слово набране."; lb.SetBounds(10, 8, 280, 34); f.Controls.Add(lb);
        TabControl tc = new TabControl(); tc.SetBounds(10, 46, 280, 262); f.Controls.Add(tc);
        string[] titles = { "Усі мови", "EN", "RU", "UA" };
        TextBox[] tbs = new TextBox[4];
        lock (ExcLock)
        {
            for (int i = 0; i < 4; i++)
            {
                TabPage tp = new TabPage(titles[i]); tc.TabPages.Add(tp);
                TextBox tb = new TextBox(); tb.Multiline = true; tb.ScrollBars = ScrollBars.Vertical; tb.AcceptsReturn = true; tb.Dock = DockStyle.Fill;
                List<string> l = new List<string>(Exc[ExcIds[i]]); l.Sort();
                tb.Text = string.Join("\r\n", l.ToArray()); tb.Select(0, 0); tp.Controls.Add(tb); tbs[i] = tb;
            }
        }
        Button ok = new Button(); ok.Text = "OK"; ok.SetBounds(130, 320, 76, 28); f.Controls.Add(ok);
        Button no = new Button(); no.Text = "Скасувати"; no.SetBounds(212, 320, 76, 28); no.DialogResult = DialogResult.Cancel; f.Controls.Add(no);
        f.CancelButton = no;
        ok.Click += delegate
        {
            List<string> lines = new List<string>();
            for (int i = 0; i < 4; i++) { lines.Add("[" + ExcNames[i] + "]"); lines.AddRange(tbs[i].Text.Split('\n')); }
            Dictionary<int, HashSet<string>> parsed = ParseExc(lines.ToArray());
            lock (ExcLock) Exc = parsed;
            SaveExc(); f.DialogResult = DialogResult.OK;
        };
        f.TopMost = true;
        try { f.ShowDialog(); } finally { f.Dispose(); excForm = null; }
    }

    static void ShowApps(int initialTab)
    {
        if (appsForm != null && !appsForm.IsDisposed) { appsForm.Activate(); return; }
        Form f = new Form(); appsForm = f;
        f.Icon = AppIcon(); f.Font = UiFont; f.Text = "Програми-винятки"; f.StartPosition = FormStartPosition.CenterScreen;
        f.ClientSize = new Size(340, 404); f.FormBorderStyle = FormBorderStyle.FixedDialog; f.MaximizeBox = false; f.MinimizeBox = false;
        List<string> run = new List<string>();
        foreach (Process p in Process.GetProcesses())
        {
            using (p)
            {
                try { string a = p.ProcessName.ToLowerInvariant(); if (p.MainWindowHandle != IntPtr.Zero && (uint)p.Id != myPid && !run.Contains(a)) run.Add(a); }
                catch { }
            }
        }
        run.Sort();
        TabControl tc = new TabControl(); tc.SetBounds(10, 10, 320, 344); f.Controls.Add(tc);
        string[] tabTitles = { "Без автоперемикання", "Без автовиправлення" };
        string[] tabHints =
        {
            "Тут мова сама не перемикається (при пробілі й у паролях).\r\nКлавіші мов і Pause працюють.",
            "Тут вимкнене автовиправлення й опечатки при пробілі\r\n(термінали, редактори коду). Ручний Pause працює."
        };
        string[][] srcLists = { NoSwitchApps, NoAutoApps };
        ComboBox[] cbs = new ComboBox[2];
        ListBox[] lss = new ListBox[2];
        Button[] adds = new Button[2];
        Button ok = new Button(); ok.Text = "OK"; ok.SetBounds(172, 364, 74, 28); f.Controls.Add(ok);
        Button no = new Button(); no.Text = "Скасувати"; no.SetBounds(252, 364, 78, 28); no.DialogResult = DialogResult.Cancel; f.Controls.Add(no);
        f.CancelButton = no; f.AcceptButton = ok;

        for (int i = 0; i < 2; i++)
        {
            int idx = i;
            TabPage tp = new TabPage(tabTitles[i]); tc.TabPages.Add(tp);
            Label lb = new Label(); lb.Text = tabHints[i]; lb.SetBounds(8, 8, 296, 36); tp.Controls.Add(lb);
            ComboBox cb = new ComboBox(); cb.SetBounds(8, 48, 210, 24); cb.Items.AddRange(run.ToArray()); tp.Controls.Add(cb);
            Button add = new Button(); add.Text = "Додати"; add.SetBounds(224, 46, 80, 28); tp.Controls.Add(add);
            ListBox ls = new ListBox(); ls.SetBounds(8, 80, 296, 194); ls.SelectionMode = SelectionMode.MultiExtended; ls.Sorted = true;
            ls.Items.AddRange(srcLists[i]); tp.Controls.Add(ls);
            Action<string> put = delegate(string s) { string a = AppName(s); if (a.Length > 0 && !ls.Items.Contains(a)) ls.Items.Add(a); };
            add.Click += delegate { put(cb.Text); cb.Text = ""; };
            Button br = new Button(); br.Text = "Файл..."; br.SetBounds(8, 282, 74, 28); tp.Controls.Add(br);
            br.Click += delegate
            {
                using (OpenFileDialog d = new OpenFileDialog())
                {
                    d.Filter = "Програми (*.exe)|*.exe"; d.Multiselect = true;
                    if (d.ShowDialog(f) == DialogResult.OK) foreach (string x in d.FileNames) put(x);
                }
            };
            Button del = new Button(); del.Text = "Видалити"; del.SetBounds(88, 282, 80, 28); tp.Controls.Add(del);
            del.Click += delegate { while (ls.SelectedIndices.Count > 0) ls.Items.RemoveAt(ls.SelectedIndices[0]); };
            ls.KeyDown += delegate(object o, KeyEventArgs e) { if (e.KeyCode == Keys.Delete) del.PerformClick(); };
            cb.Enter += delegate { f.AcceptButton = adds[idx]; };
            cb.Leave += delegate { f.AcceptButton = ok; };
            cbs[i] = cb; lss[i] = ls; adds[i] = add;
        }
        if (initialTab >= 0 && initialTab < tc.TabPages.Count) tc.SelectedIndex = initialTab;
        ok.Click += delegate
        {
            for (int i = 0; i < 2; i++)
            {
                string extra = AppName(cbs[i].Text);
                if (extra.Length > 0 && !lss[i].Items.Contains(extra)) lss[i].Items.Add(extra);
                string[] a = new string[lss[i].Items.Count]; lss[i].Items.CopyTo(a, 0);
                if (i == 0) NoSwitchApps = ParseApps(a); else NoAutoApps = ParseApps(a);
            }
            SaveCfg(); f.DialogResult = DialogResult.OK;
        };
        f.TopMost = true;
        try { f.ShowDialog(); } finally { f.Dispose(); appsForm = null; }
    }

    static string SpellTag(int lang) { return lang == 0x409 ? "en-US" : lang == 0x419 ? "ru-RU" : lang == 0x422 ? "uk-UA" : null; }

    static string BufToText(List<Rec> b, int count, int lang)
    {
        IntPtr h = FindHkl(lang); if (h == IntPtr.Zero) return "";
        bool capsOn = (GetKeyState(0x14) & 1) != 0;
        StringBuilder sb = new StringBuilder();
        for (int i = 0; i < count; i++)
        {
            Rec r = b[i]; uint vk = MapVirtualKeyEx(r.scan, 3, h);
            byte[] ks = new byte[256];
            if (r.shift) ks[0x10] = 0x80;
            if (capsOn) ks[0x14] = 0x01;
            StringBuilder o = new StringBuilder(8);
            if (ToUnicodeEx(vk, r.scan, ks, o, 8, 4, h) == 1) sb.Append(o[0]); else sb.Append('?');
        }
        return sb.ToString();
    }

    // true - слово правильне (або перевірити не можемо / нема літер)
    static bool WordOk(ISpellCheckerFactory f, string w, int lang, out bool hasLetters)
    {
        w = TrimWord(w);
        hasLetters = false; foreach (char c in w) if (char.IsLetter(c)) hasLetters = true;
        string tag = SpellTag(lang);
        if (!hasLetters || tag == null || !f.IsSupported(tag)) return true;
        ISpellChecker sc = f.CreateSpellChecker(tag);
        IEnumSpellingError err = null; object e = null;
        try { err = sc.Check(w); return err.Next(out e) != 0; }
        finally
        {
            if (e != null && Marshal.IsComObject(e)) Marshal.ReleaseComObject(e);
            if (err != null) Marshal.ReleaseComObject(err);
            if (sc != null) Marshal.ReleaseComObject(sc);
        }
    }

    // Журнал рішень автовиправлення: створіть порожній файл KeylaPlus.debug поруч з exe (пише KeylaPlus.log)
    static readonly object LogLock = new object();
    static void Log(string s)
    {
        try
        {
            if (!File.Exists(Path.Combine(Dir, "KeylaPlus.debug"))) return;
            string p = Path.Combine(Dir, "KeylaPlus.log");
            lock (LogLock)
            {
                if (File.Exists(p) && new FileInfo(p).Length > 512 * 1024)
                {
                    string old = p + ".old";
                    if (File.Exists(old)) File.Delete(old);
                    File.Move(p, old);
                }
                File.AppendAllText(p, DateTime.Now.ToString("HH:mm:ss ") + s + "\r\n", Encoding.UTF8);
            }
        }
        catch { }
    }

    static void AutoCheck(List<Rec> b, int ver)
    {
        Thread.Sleep(40);
        ISpellCheckerFactory f = null;
        try
        {
            int n = b.Count - 1; // без пробілу в кінці
            if (n < 3) return;
            lock (BufLock) { if (bufVer != ver) return; }
            int cur = CurLang();
            string src = BufToText(b, n, cur);
            Log("word len=" + n + " lang=" + cur.ToString("X3") + " text=[" + src + "]");
            if (!Cycle.Contains(cur)) { Log("  skip: language not in cycle"); return; }
            if (SkipSecure)
            {
                string app = FgProcess();
                if (Array.IndexOf(NoAutoApps, app) >= 0) { Log("  skip: app " + app); return; }
                if (PasswordFocused()) { Log("  skip: password field"); return; }
            }
            foreach (char c in src) if (char.IsDigit(c)) return;
            if (IsException(src, cur)) { Log("  skip: exception"); return; }
            f = (ISpellCheckerFactory)Activator.CreateInstance(Type.GetTypeFromCLSID(new Guid("7AB36653-1796-484B-BDFA-E74F1DB7C1DC")));
            bool hl;
            if (WordOk(f, src, cur, out hl)) { Log("  skip: word ok in current language"); return; }
            bool noSwitch = Auto && FgNoSwitch();
            if (noSwitch) Log("  no auto switch in this app");
            foreach (int lang in Prio())
            {
                if (lang == cur || !Auto || noSwitch) continue;
                if (FindHkl(lang) == IntPtr.Zero) continue;
                string t = BufToText(b, n, lang);
                if (WordOk(f, t, lang, out hl) && hl)
                {
                    lock (ConvertLock)
                    {
                        lock (BufLock) { if (bufVer != ver) return; } // користувач уже друкує далі
                        Log("  FIX -> " + lang.ToString("X3") + " [" + t + "]");
                        if (ConvertTypedTo(b, lang, ver))
                            lastAuto = new AutoFix { srcLang = cur, word = src };
                    }
                    return;
                }
            }
            if (TypoFix) TypoCheck(f, b, ver, cur, src);
        }
        catch { }
        finally { if (f != null) Marshal.ReleaseComObject(f); }
    }

    static void ConvertTyped(List<Rec> b, int cur, int ver)
    {
        List<int> order; int nextPos;
        lock (BufLock)
        {
            if (pauseOrder == null || pauseVer != ver)
            {
                pauseOrder = BuildPauseOrder(cur);
                pausePos = 0;
                pauseVer = ver;
            }
            if (pauseOrder.Count < 2) return;
            nextPos = (pausePos + 1) % pauseOrder.Count;
            order = pauseOrder;
        }
        if (ConvertTypedTo(b, order[nextPos], -1))
        {
            lock (BufLock) { if (pauseVer == ver && pauseOrder == order) pausePos = nextPos; }
        }
    }

    static bool ConvertTypedTo(List<Rec> b, int target, int expectedVer)
    {
        IntPtr h = FindHkl(target);
        if (h == IntPtr.Zero) return false;
        if (!SwitchToAndWait(target, h)) return false;
        Thread.Sleep(20);
        if (expectedVer >= 0) { lock (BufLock) { if (bufVer != expectedVer) return false; } }
        List<INPUT> l = new List<INPUT>();
        for (int i = 0; i < b.Count; i++) { l.Add(KeyIn(0x08, 0, false, false, false)); l.Add(KeyIn(0x08, 0, true, false, false)); }
        AppendRecs(l, b);
        Send(l);
        return true;
    }

    static void AppendRecs(List<INPUT> l, List<Rec> b)
    {
        foreach (Rec r in b)
        {
            if (r.shift) l.Add(KeyIn(0, 0x2A, false, true, false));
            l.Add(KeyIn(0, r.scan, false, true, false));
            l.Add(KeyIn(0, r.scan, true, true, false));
            if (r.shift) l.Add(KeyIn(0, 0x2A, true, true, false));
        }
    }

    class SelState { public string orig; public int origLang; public List<int> order; public int pos; public int lastLen; public IntPtr hwnd; }
    static SelState lastSel;

    static int CaretLen(string s)
    {
        int n = 0;
        for (int i = 0; i < s.Length; i++)
        {
            if (s[i] == '\r' && i + 1 < s.Length && s[i + 1] == '\n') continue;
            if (char.IsLowSurrogate(s[i])) continue;
            n++;
        }
        return n;
    }
    static void SelectLeft(int count)
    {
        if (count <= 0) return;
        List<INPUT> l = new List<INPUT>(count * 2 + 2);
        l.Add(KeyIn(0xA0, 0x2A, false, false, false)); // LShift down
        for (int i = 0; i < count; i++)
        {
            l.Add(KeyIn(0x25, 0x4B, false, false, true)); // Left down (extended)
            l.Add(KeyIn(0x25, 0x4B, true, false, true));  // Left up (extended)
        }
        l.Add(KeyIn(0xA0, 0x2A, true, false, false));  // LShift up
        Send(l);
    }

    class ClipSnap { public string text; public Image img; public System.Collections.Specialized.StringCollection files; public bool hadData; }
    static ClipSnap CaptureClip()
    {
        ClipSnap old = new ClipSnap();
        try
        {
            if (Clipboard.ContainsText()) { old.text = Clipboard.GetText(); old.hadData = true; }
            else if (Clipboard.ContainsImage()) { old.img = Clipboard.GetImage(); old.hadData = true; }
            else if (Clipboard.ContainsFileDropList()) { old.files = Clipboard.GetFileDropList(); old.hadData = true; }
        }
        catch { }
        return old;
    }
    static DataObject MakeNoHistoryData()
    {
        DataObject d = new DataObject();
        d.SetData("ExcludeClipboardContentFromMonitorProcessing", false, new MemoryStream(new byte[4]));
        d.SetData("CanIncludeInClipboardHistory", false, new MemoryStream(new byte[4]));
        d.SetData("CanUploadToCloudClipboard", false, new MemoryStream(new byte[4]));
        return d;
    }
    static void SetClipNoHistory(string text)
    {
        DataObject d = MakeNoHistoryData();
        d.SetText(text);
        Clipboard.SetDataObject(d, true);
    }

    static void ConvertSelection(int cur)
    {
        IntPtr fg = GetForegroundWindow();
        SelState ss = lastSel;
        if (ss != null && ss.hwnd == fg && ss.order.Count >= 2 && ss.lastLen > 0 && ss.lastLen <= 300)
        {
            int nextPos = (ss.pos + 1) % ss.order.Count;
            int target = ss.order[nextPos];
            string res = (nextPos == 0) ? ss.orig : ConvertText(ss.orig, ss.origLang, target);
            ClipSnap old = CaptureClip();
            try { SetClipNoHistory(res); } catch { if (old.img != null) old.img.Dispose(); return; }
            SelectLeft(ss.lastLen);
            Thread.Sleep(30);
            Combo(0x11, 0x56); // Ctrl+V
            Thread.Sleep(200);
            Restore(old);
            SwitchTo(target);
            ss.pos = nextPos;
            ss.lastLen = CaretLen(res);
            return;
        }
        lastSel = null;
        ClipSnap prev = CaptureClip();
        const string mark = "\u0001keyla-plus-mark";
        try { SetClipNoHistory(mark); } catch { if (prev.img != null) prev.img.Dispose(); return; }
        Combo(0x11, 0x43); // Ctrl+C
        string got = null;
        for (int i = 0; i < 25; i++)
        {
            Thread.Sleep(20);
            try { if (Clipboard.ContainsText()) { string t = Clipboard.GetText(); if (t != mark) { got = t; break; } } } catch { }
        }
        if (string.IsNullOrEmpty(got)) { Restore(prev); return; }
        int src = DetectLang(got, cur);
        List<int> order = BuildPauseOrder(src);
        if (order.Count < 2) { Restore(prev); return; }
        int dst = order[1];
        string conv = ConvertText(got, src, dst);
        try { SetClipNoHistory(conv); } catch { Restore(prev); return; }
        Combo(0x11, 0x56); // Ctrl+V
        Thread.Sleep(200);
        Restore(prev);
        SwitchTo(dst);
        int clen = CaretLen(conv);
        if (clen > 0 && clen <= 300)
            lastSel = new SelState { orig = got, origLang = src, order = order, pos = 1, lastLen = clen, hwnd = fg };
    }
    static void Restore(ClipSnap old)
    {
        try
        {
            if (old == null || !old.hadData) Clipboard.Clear();
            else
            {
                DataObject d = MakeNoHistoryData();
                if (old.text != null) d.SetText(old.text);
                else if (old.img != null) d.SetImage(old.img);
                else if (old.files != null) d.SetFileDropList(old.files);
                Clipboard.SetDataObject(d, true);
            }
        }
        catch { }
        finally { if (old != null && old.img != null) old.img.Dispose(); }
    }

    static int DetectLang(string text, int cur)
    {
        int best = cur, bestScore = -1;
        List<int> order = new List<int>(Cycle);
        if (order.Contains(cur)) { order.Remove(cur); order.Insert(0, cur); }
        foreach (int lang in order)
        {
            IntPtr h = FindHkl(lang); if (h == IntPtr.Zero) continue;
            int score = 0;
            foreach (char c in text) if (char.IsLetter(c) && VkKeyScanEx(c, h) != -1) score++;
            if (score > bestScore) { bestScore = score; best = lang; }
        }
        return best;
    }

    static string ConvertText(string text, int src, int dst)
    {
        IntPtr hs = FindHkl(src), hd = FindHkl(dst);
        if (hs == IntPtr.Zero || hd == IntPtr.Zero) return text;
        StringBuilder sb = new StringBuilder();
        foreach (char c in text)
        {
            short r = VkKeyScanEx(c, hs);
            if (r == -1) { sb.Append(c); continue; }
            uint vk = (uint)(r & 0xFF); int st = (r >> 8) & 0xFF;
            if (st != 0 && st != 1) { sb.Append(c); continue; }
            uint scan = MapVirtualKeyEx(vk, 0, hs);
            uint dvk = scan != 0 ? MapVirtualKeyEx(scan, 3, hd) : vk;
            if (dvk == 0) dvk = vk;
            byte[] ks = new byte[256]; if (st == 1) ks[0x10] = 0x80;
            StringBuilder o = new StringBuilder(8);
            int rc = ToUnicodeEx(dvk, scan, ks, o, 8, 4, hd);
            if (rc == 1) sb.Append(o[0]); else sb.Append(c);
        }
        return sb.ToString();
    }

    // ---------- Іконка в треї ----------
    static NotifyIcon tray; static Icon curIcon; static int shownLang = -1; static bool shownPaused;
    static IntPtr lastAppFg, lastAppWnd; static string lastAppProc = "";
    static bool IsShellTray(IntPtr h)
    {
        StringBuilder cls = new StringBuilder(64);
        if (GetClassName(h, cls, cls.Capacity) <= 0) return false;
        string cn = cls.ToString();
        return cn == "Shell_TrayWnd" || cn == "Shell_SecondaryTrayWnd" || cn == "NotifyIconOverflowWindow" || cn == "TopLevelOverflowWindow";
    }
    static Icon MakeIcon(string text, Color bg)
    {
        using (Bitmap b = new Bitmap(16, 16))
        using (Graphics g = Graphics.FromImage(b))
        {
            g.Clear(bg); g.TextRenderingHint = TextRenderingHint.SingleBitPerPixelGridFit;
            using (Font f = new Font("Segoe UI", 7.5f, FontStyle.Bold))
            using (StringFormat sf = new StringFormat())
            {
                sf.Alignment = StringAlignment.Center; sf.LineAlignment = StringAlignment.Center;
                g.DrawString(text, f, Brushes.White, new RectangleF(0, 0, 16, 16), sf);
            }
            IntPtr h = b.GetHicon();
            try { using (Icon tmp = Icon.FromHandle(h)) return (Icon)tmp.Clone(); }
            finally { DestroyIcon(h); }
        }
    }
    static Icon MakePausedIcon(string text)
    {
        using (Bitmap b = new Bitmap(16, 16))
        using (Graphics g = Graphics.FromImage(b))
        {
            g.Clear(Color.FromArgb(90, 90, 90)); g.TextRenderingHint = TextRenderingHint.SingleBitPerPixelGridFit;
            using (Font f = new Font("Segoe UI", 7.5f, FontStyle.Bold))
            using (Brush br = new SolidBrush(Color.FromArgb(205, 205, 205)))
            using (StringFormat sf = new StringFormat())
            {
                sf.Alignment = StringAlignment.Center; sf.LineAlignment = StringAlignment.Center;
                g.DrawString(text, f, br, new RectangleF(0, 0, 16, 16), sf);
            }
            using (Pen pen = new Pen(Color.FromArgb(220, 70, 70), 1.5f)) g.DrawLine(pen, 1, 14, 14, 1);
            IntPtr h = b.GetHicon();
            try { using (Icon tmp = Icon.FromHandle(h)) return (Icon)tmp.Clone(); }
            finally { DestroyIcon(h); }
        }
    }
    // Фоново стежить за фокусом: коли він потрапляє в поле пароля - вмикає головну мову (один раз за вхід)
    static void PwdLoop()
    {
        bool was = false;
        IntPtr lastFg = IntPtr.Zero;
        BumpPwdCheck();
        while (true)
        {
            Thread.Sleep(300);
            try
            {
                if (Paused || !PwdSwitch) { was = false; continue; }
                IntPtr fg = GetForegroundWindow();
                if (fg != lastFg) { lastFg = fg; was = false; BumpPwdCheck(); }
                if (unchecked(pwdCheckUntil - Environment.TickCount) <= 0) continue;
                if (FgNoSwitch()) { was = false; continue; }
                bool now = PasswordFocused();
                if (now && !was && Cycle.Contains(MainLang) && CurLang() != MainLang) SwitchTo(MainLang);
                was = now;
            }
            catch { }
        }
    }

    static Icon appIcon;
    static Icon AppIcon()
    {
        if (appIcon == null) { try { appIcon = Icon.ExtractAssociatedIcon(Application.ExecutablePath); } catch { } }
        return appIcon;
    }

    static Icon MakeFlag(int lang)
    {
        using (Bitmap b = new Bitmap(16, 16))
        using (Graphics g = Graphics.FromImage(b))
        {
            g.Clear(Color.Transparent);
            Rectangle r = new Rectangle(0, 2, 16, 12);
            if (lang == 0x422)       // Україна: блакитний і жовтий
            {
                using (Brush t = new SolidBrush(Color.FromArgb(0, 87, 183))) g.FillRectangle(t, r.X, r.Y, 16, 6);
                using (Brush u = new SolidBrush(Color.FromArgb(255, 215, 0))) g.FillRectangle(u, r.X, r.Y + 6, 16, 6);
            }
            else if (lang == 0x419)  // Росія: білий, синій, червоний
            {
                g.FillRectangle(Brushes.White, r.X, r.Y, 16, 4);
                using (Brush m = new SolidBrush(Color.FromArgb(0, 57, 166))) g.FillRectangle(m, r.X, r.Y + 4, 16, 4);
                using (Brush u = new SolidBrush(Color.FromArgb(213, 43, 30))) g.FillRectangle(u, r.X, r.Y + 8, 16, 4);
            }
            else                     // США: смуги і синій кантон
            {
                using (Brush red = new SolidBrush(Color.FromArgb(200, 30, 50)))
                    for (int i = 0; i < 12; i++) g.FillRectangle((i / 2) % 2 == 0 ? red : Brushes.White, r.X, r.Y + i, 16, 1);
                using (Brush blue = new SolidBrush(Color.FromArgb(40, 60, 140))) g.FillRectangle(blue, r.X, r.Y, 8, 6);
                g.FillRectangle(Brushes.White, r.X + 2, r.Y + 2, 1, 1); g.FillRectangle(Brushes.White, r.X + 5, r.Y + 2, 1, 1);
                g.FillRectangle(Brushes.White, r.X + 3, r.Y + 4, 1, 1);
            }
            using (Pen pen = new Pen(Color.FromArgb(120, 60, 60, 60))) g.DrawRectangle(pen, r.X, r.Y, 15, 11);
            IntPtr h = b.GetHicon();
            try { using (Icon tmp = Icon.FromHandle(h)) return (Icon)tmp.Clone(); }
            finally { DestroyIcon(h); }
        }
    }

    static void UpdateTray()
    {
        IntPtr fg = GetForegroundWindow();
        bool isApp = false;
        if (fg != IntPtr.Zero)
        {
            uint pid; GetWindowThreadProcessId(fg, out pid);
            if (pid != myPid && !IsShellTray(fg))
            {
                isApp = true;
                lastAppFg = fg;
                lastAppWnd = TargetWnd();
                string p = FgProcess();
                if (p.Length > 0) lastAppProc = p;
            }
        }
        int l = isApp ? CurLang() : (lastAppWnd != IntPtr.Zero ? LangOfWnd(lastAppWnd, lastAppFg) : CurLang());
        if (l == 0)
        {
            if (curIcon != null) return;
            l = (int)((long)GetKeyboardLayout(0) & 0xFFFF);
            if (l == 0) l = MainLang;
        }
        bool pState = Paused;
        if (l == shownLang && pState == shownPaused) return;
        shownLang = l; shownPaused = pState;
        string t; Color c;
        switch (l)
        {
            case 0x409: t = "EN"; c = Color.FromArgb(40, 90, 170); break;
            case 0x419: t = "RU"; c = Color.FromArgb(170, 50, 50); break;
            case 0x422: t = "UA"; c = Color.FromArgb(200, 150, 0); break;
            default: t = l.ToString("X3"); c = Color.Gray; break;
        }
        Icon old = curIcon;
        curIcon = pState ? MakePausedIcon(t) : ((TrayFlags && (l == 0x409 || l == 0x419 || l == 0x422)) ? MakeFlag(l) : MakeIcon(t, c));
        tray.Icon = curIcon; if (old != null) old.Dispose();
        tray.Text = pState ? ("KeylaPlus: призупинено (" + t + ")") : ("KeylaPlus: " + t);
    }

    static void SwitchLastAppNext()
    {
        if (Cycle.Count < 2) return;
        IntPtr w = lastAppWnd != IntPtr.Zero ? lastAppWnd : lastAppFg;
        if (w == IntPtr.Zero) return;
        int cur = LangOfWnd(w, lastAppFg);
        int next = NextLang(cur);
        IntPtr h = FindHkl(next);
        if (h != IntPtr.Zero) { PostMessage(w, 0x0050, IntPtr.Zero, h); shownLang = -1; }
    }

    static void ToggleAppNoSwitch(string app)
    {
        if (string.IsNullOrEmpty(app)) return;
        List<string> l = new List<string>(NoSwitchApps);
        if (l.Contains(app)) l.Remove(app); else l.Add(app);
        NoSwitchApps = ParseApps(l);
        SaveCfg();
    }

    const string RunKey = @"Software\Microsoft\Windows\CurrentVersion\Run";
    static bool AutoStart()
    {
        using (RegistryKey k = Registry.CurrentUser.OpenSubKey(RunKey)) return k != null && k.GetValue("KeylaPlus") != null;
    }
    static void SetAutoStart(bool on)
    {
        using (RegistryKey k = on ? Registry.CurrentUser.CreateSubKey(RunKey) : Registry.CurrentUser.OpenSubKey(RunKey, true))
        { if (k == null) return; if (on) k.SetValue("KeylaPlus", "\"" + Application.ExecutablePath + "\""); else k.DeleteValue("KeylaPlus", false); }
    }

    [STAThread]
    static void Main()
    {
        bool created;
        Mutex mx = new Mutex(true, "KeylaPlus_single_instance", out created);
        if (!created) { mx.Close(); return; }
        Application.EnableVisualStyles();
        Application.SetCompatibleTextRenderingDefault(false);
        LoadCfg(); LoadExceptions();

        IntPtr mod;
        using (Process me = Process.GetCurrentProcess()) { myPid = (uint)me.Id; mod = GetModuleHandle(me.MainModule.ModuleName); }
        hKb = SetWindowsHookEx(13, kbProc, mod, 0);
        hMs = SetWindowsHookEx(14, msProc, mod, 0);

        bool restart = false;
        Thread pw = new Thread(PwdLoop); pw.IsBackground = true; pw.Start();
        tray = new NotifyIcon();
        tray.Icon = AppIcon();
        tray.Text = "KeylaPlus";
        tray.Visible = true;
        ContextMenuStrip menu = new ContextMenuStrip();
        ToolStripMenuItem miPause = new ToolStripMenuItem("Призупинити KeylaPlus");
        miPause.Click += delegate
        {
            Paused = !Paused;
            if (Paused) { BufClear(); down.Clear(); swallowUp.Clear(); tapVk = 0; }
            shownLang = -1; UpdateTray();
        };
        ToolStripMenuItem miAuto = new ToolStripMenuItem("Автовиправлення при пробілі");
        miAuto.Click += delegate { Auto = !Auto; SaveCfg(); };
        ToolStripMenuItem miCurApp = new ToolStripMenuItem("Не автоперемикати в ...");
        miCurApp.Click += delegate { ToggleAppNoSwitch(lastAppProc); };
        ToolStripMenuItem auto = new ToolStripMenuItem("Автозапуск");
        auto.Click += delegate { SetAutoStart(!auto.Checked); auto.Checked = AutoStart(); };
        menu.Items.Add(miPause);
        menu.Items.Add(miAuto);
        menu.Items.Add(miCurApp);
        menu.Items.Add(new ToolStripSeparator());
        menu.Items.Add(auto);
        menu.Items.Add("Налаштування...", null, delegate { ShowSettings(); });
        menu.Items.Add("Програми-винятки...", null, delegate { ShowApps(0); });
        menu.Items.Add("Відкрити ini", null, delegate { Process.Start("notepad.exe", "\"" + IniPath + "\""); });
        menu.Items.Add("Перечитати ini", null, delegate { LoadCfg(); LoadExceptions(); shownLang = -1; UpdateTray(); });
        menu.Items.Add("Перезапустити", null, delegate { restart = true; Application.Exit(); });
        menu.Items.Add(new ToolStripSeparator());
        menu.Items.Add("Вихід", null, delegate { Application.Exit(); });
        menu.Opening += delegate
        {
            miPause.Checked = Paused;
            miAuto.Checked = Auto;
            auto.Checked = AutoStart();
            if (lastAppProc.Length > 0)
            {
                miCurApp.Visible = true;
                miCurApp.Text = "Не автоперемикати в " + lastAppProc;
                miCurApp.Checked = Array.IndexOf(NoSwitchApps, lastAppProc) >= 0;
            }
            else miCurApp.Visible = false;
        };
        tray.ContextMenuStrip = menu;

        System.Windows.Forms.Timer clickTm = new System.Windows.Forms.Timer();
        clickTm.Interval = Math.Min(300, Math.Max(180, SystemInformation.DoubleClickTime / 2));
        clickTm.Tick += delegate { clickTm.Stop(); SwitchLastAppNext(); };
        tray.MouseClick += delegate(object o, MouseEventArgs e)
        {
            if (e.Button == MouseButtons.Left) { clickTm.Stop(); clickTm.Start(); }
        };
        tray.MouseDoubleClick += delegate(object o, MouseEventArgs e)
        {
            if (e.Button == MouseButtons.Left) { clickTm.Stop(); ShowSettings(); }
        };

        System.Windows.Forms.Timer tm = new System.Windows.Forms.Timer(); tm.Interval = 150;
        tm.Tick += delegate { UpdateTray(); }; tm.Start();
        UpdateTray();

        Application.Run();
        clickTm.Stop(); clickTm.Dispose();
        tm.Stop(); tm.Dispose();
        tray.Visible = false; tray.Dispose();
        menu.Dispose();
        if (curIcon != null) curIcon.Dispose();
        if (appIcon != null) appIcon.Dispose();
        if (hKb != IntPtr.Zero) UnhookWindowsHookEx(hKb);
        if (hMs != IntPtr.Zero) UnhookWindowsHookEx(hMs);
        mx.ReleaseMutex(); mx.Close();
        if (restart) Process.Start(Application.ExecutablePath);
    }
}
