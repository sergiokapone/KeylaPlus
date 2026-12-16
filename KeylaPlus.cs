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

    [DllImport("user32.dll", SetLastError = true)] static extern IntPtr SetWindowsHookEx(int id, HookProc p, IntPtr mod, uint thread);
    [DllImport("user32.dll")] static extern IntPtr CallNextHookEx(IntPtr h, int n, IntPtr w, IntPtr l);
    [DllImport("user32.dll")] static extern bool UnhookWindowsHookEx(IntPtr h);
    [DllImport("kernel32.dll")] static extern IntPtr GetModuleHandle(string name);
    [DllImport("user32.dll")] static extern uint SendInput(uint n, INPUT[] inp, int size);
    [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [DllImport("user32.dll")] static extern IntPtr GetKeyboardLayout(uint thread);
    [DllImport("user32.dll")] static extern int GetKeyboardLayoutList(int n, IntPtr[] list);
    [DllImport("user32.dll")] static extern bool PostMessage(IntPtr h, uint msg, IntPtr w, IntPtr l);
    [DllImport("user32.dll")] static extern short VkKeyScanEx(char c, IntPtr hkl);
    [DllImport("user32.dll")] static extern uint MapVirtualKeyEx(uint code, uint type, IntPtr hkl);
    [DllImport("user32.dll")] static extern int ToUnicodeEx(uint vk, uint scan, byte[] state, [Out, MarshalAs(UnmanagedType.LPWStr)] StringBuilder buf, int len, uint flags, IntPtr hkl);
    [DllImport("user32.dll")] static extern short GetKeyState(int vk);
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
    static string[] LangKey = { "CapsLock", "LShift", "LCtrl" };
    static string ConvertName = "Pause";
    static int CapsLang, TapMs = 700;
    static uint ConvertVk = 0x13; // Pause
    static Dictionary<uint, int> TapMap = new Dictionary<uint, int>(); // vk модифікатора -> мова
    static List<int> Cycle = new List<int>();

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
        if (d.TryGetValue("TapMs", out v)) int.TryParse(v, out TapMs);
        if (d.TryGetValue("Auto", out v)) Auto = (v == "1");
        if (d.TryGetValue("Typo", out v)) TypoFix = (v == "1");
        if (d.TryGetValue("TrayFlags", out v)) TrayFlags = (v == "1");
        if (d.TryGetValue("PwdSwitch", out v)) PwdSwitch = (v == "1");
        if (d.TryGetValue("Main", out v)) { int mi = Array.IndexOf(LangCodes, v.ToUpperInvariant()); if (mi >= 0) MainLang = LangIds[mi]; }
        if (d.TryGetValue("MainPause", out v)) MainPause = (v == "1");
        if (d.TryGetValue("MainNoTypo", out v)) MainNoTypo = (v == "1");
        if (d.TryGetValue("SkipSecure", out v)) SkipSecure = (v == "1");
        if (d.TryGetValue("NoAutoApps", out v)) NoAutoApps = ParseApps(v.Split(','));
        if (d.TryGetValue("NoSwitchApps", out v)) NoSwitchApps = ParseApps(v.Split(','));
        if (d.TryGetValue("Convert", out v) && v.Length > 0)
        { try { ConvertVk = (uint)(int)Enum.Parse(typeof(Keys), v, true); ConvertName = v; } catch { } }
        TapMap.Clear(); CapsLang = 0; Cycle.Clear();
        for (int i = 0; i < 3; i++)
        {
            uint vk = NameVk(LangKey[i]);
            if (vk == 0x14) CapsLang = LangIds[i]; else if (vk != 0) TapMap[vk] = LangIds[i];
            if (vk != 0 && !Cycle.Contains(LangIds[i])) Cycle.Add(LangIds[i]);
        }
    }

    static readonly Font UiFont = new Font("Segoe UI", 8.5f);

    static void ShowSettings()
    {
        Form f = new Form(); f.Icon = AppIcon(); f.Font = UiFont; f.Text = "Налаштування KeylaPlus"; f.FormBorderStyle = FormBorderStyle.FixedDialog;
        f.StartPosition = FormStartPosition.CenterScreen; f.MaximizeBox = false; f.MinimizeBox = false; f.ClientSize = new Size(330, 200);
        string[] full = { "EN - англійська (США)", "RU - російська", "UA - українська" };
        ComboBox[] cb = new ComboBox[3];
        for (int i = 0; i < 3; i++)
        {
            Label lb = new Label(); lb.Text = full[i]; lb.SetBounds(12, 18 + i * 32, 160, 20); f.Controls.Add(lb);
            cb[i] = new ComboBox(); cb[i].DropDownStyle = ComboBoxStyle.DropDownList; cb[i].SetBounds(178, 14 + i * 32, 140, 24);
            cb[i].Items.AddRange(KeyNames); cb[i].SelectedItem = LangKey[i]; if (cb[i].SelectedIndex < 0) cb[i].SelectedIndex = 0;
            f.Controls.Add(cb[i]);
        }
        Label lc = new Label(); lc.Text = "Виправити текст"; lc.SetBounds(12, 18 + 3 * 32, 160, 20); f.Controls.Add(lc);
        ComboBox cc = new ComboBox(); cc.DropDownStyle = ComboBoxStyle.DropDownList; cc.SetBounds(178, 14 + 3 * 32, 140, 24);
        new ToolTip().SetToolTip(cc, "Останнє набране слово, а якщо його немає - виділений текст");
        cc.Items.AddRange(new object[] { "Pause", "Scroll", "F9", "F10", "F11", "F12" });
        cc.SelectedItem = ConvertName; if (cc.SelectedIndex < 0) cc.SelectedIndex = 0; f.Controls.Add(cc);
        CheckBox ca = new CheckBox(); ca.Text = "Автоматично виправляти слово при пробілі"; ca.Checked = Auto; ca.SetBounds(12, 180, 310, 22); f.Controls.Add(ca);
        new ToolTip().SetToolTip(ca, "Якщо слово хибне в поточній мові, а в іншій розкладці стає правильним (словники Windows), воно перенабирається саме");
        CheckBox ct = new CheckBox(); ct.Text = "Виправляти опечатки (найближче слово)"; ct.Checked = TypoFix; ct.SetBounds(12, 204, 310, 22); f.Controls.Add(ct);
        new ToolTip().SetToolTip(ct, "Слово з опечаткою при пробілі замінюється на найближче зі словника Windows. Слова з великої літери, коротші за 4 літери і винятки не чіпає. Pause відразу після заміни - скасувати й запам'ятати слово.");
        Label lm = new Label(); lm.Text = "Головна мова"; lm.SetBounds(12, 18 + 4 * 32, 160, 20); f.Controls.Add(lm);
        ComboBox cm = new ComboBox(); cm.DropDownStyle = ComboBoxStyle.DropDownList; cm.SetBounds(178, 14 + 4 * 32, 140, 24);
        cm.Items.AddRange(LangCodes); cm.SelectedItem = MainName(); if (cm.SelectedIndex < 0) cm.SelectedIndex = 0; f.Controls.Add(cm);
        CheckBox c1 = new CheckBox(); c1.Text = "Pause повертає в головну мову"; c1.Checked = MainPause; c1.SetBounds(12, 228, 310, 22); f.Controls.Add(c1);
        CheckBox c2 = new CheckBox(); c2.Text = "Не виправляти опечатки в головній мові"; c2.Checked = MainNoTypo; c2.SetBounds(12, 252, 310, 22); f.Controls.Add(c2);
        CheckBox c3 = new CheckBox(); c3.Text = "Не автовиправляти в полях пароля і терміналах"; c3.Checked = SkipSecure; c3.SetBounds(12, 276, 310, 22); f.Controls.Add(c3);
        CheckBox c4 = new CheckBox(); c4.Text = "Значок мови в треї - прапорці (інакше літери)"; c4.Checked = TrayFlags; c4.SetBounds(12, 300, 310, 22); f.Controls.Add(c4);
        CheckBox c5 = new CheckBox(); c5.Text = "У полях пароля вмикати головну мову"; c5.Checked = PwdSwitch; c5.SetBounds(12, 324, 310, 22); f.Controls.Add(c5);
        new ToolTip().SetToolTip(c3, "Поля пароля і програми зі списку NoAutoApps в KeylaPlus.ini (термінали, редактори коду). Ручний Pause працює скрізь.");
        f.ClientSize = new Size(330, 394);
        Button ex = new Button(); ex.Text = "Винятки..."; ex.SetBounds(12, 358, 72, 28); f.Controls.Add(ex);
        ex.Click += delegate { ShowExceptions(); };
        Button ap = new Button(); ap.Text = "Програми..."; ap.SetBounds(88, 358, 80, 28); f.Controls.Add(ap);
        ap.Click += delegate { ShowApps(); };
        Button ok = new Button(); ok.Text = "OK"; ok.SetBounds(172, 358, 66, 28); f.Controls.Add(ok);
        Button no = new Button(); no.Text = "Скасувати"; no.SetBounds(242, 358, 76, 28); no.DialogResult = DialogResult.Cancel; f.Controls.Add(no);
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
            ConvertName = (string)cc.SelectedItem; Auto = ca.Checked; TypoFix = ct.Checked; MainLang = LangIds[cm.SelectedIndex]; MainPause = c1.Checked; MainNoTypo = c2.Checked; SkipSecure = c3.Checked; TrayFlags = c4.Checked; PwdSwitch = c5.Checked; shownLang = -1;
            SaveCfg(); LoadCfg(); f.DialogResult = DialogResult.OK;
        };
        f.TopMost = true; f.ShowDialog(); f.Dispose();
    }

    // ---------- Розкладки ----------
    static IntPtr FindHkl(int lang)
    {
        int n = GetKeyboardLayoutList(0, null);
        IntPtr[] a = new IntPtr[n];
        GetKeyboardLayoutList(n, a);
        foreach (IntPtr h in a) if (((long)h & 0xFFFF) == lang) return h;
        return IntPtr.Zero;
    }
    static int CurLang()
    {
        uint pid; uint th = GetWindowThreadProcessId(GetForegroundWindow(), out pid);
        return (int)((long)GetKeyboardLayout(th) & 0xFFFF);
    }
    static void SwitchTo(int lang)
    {
        IntPtr h = FindHkl(lang);
        if (h == IntPtr.Zero) return;
        PostMessage(GetForegroundWindow(), 0x0050, IntPtr.Zero, h); // WM_INPUTLANGCHANGEREQUEST
    }
    static int NextLang(int cur)
    {
        if (Cycle.Count == 0) return cur;
        int i = Cycle.IndexOf(cur);
        return Cycle[(i + 1) % Cycle.Count];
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
    static void BufClear() { lastAuto = null; lock (BufLock) Buf.Clear(); }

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

    static IntPtr MsProc(int n, IntPtr w, IntPtr l)
    {
        if (n >= 0)
        {
            int m = (int)w;
            if (m == 0x201 || m == 0x204 || m == 0x207) { tapVk = 0; BufClear(); }
        }
        return CallNextHookEx(hMs, n, w, l);
    }

    static IntPtr KbProc(int n, IntPtr w, IntPtr l)
    {
        if (n >= 0)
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
        if (!isDown)
        {
            down.Remove(vk);
            if (swallowUp.Remove(vk)) return true;
            int lang;
            if (tapVk == vk && down.Count == 0 && unchecked(k.time - tapTime) <= (uint)TapMs && TapMap.TryGetValue(vk, out lang))
            {
                if (IsAlt(vk)) Tap(0xE8); // щоб одиночний Alt не відкрив меню програми
                SwitchTo(lang);
            }
            tapVk = 0;
            return false;
        }

        bool repeat = down.Contains(vk);

        // CapsLock - перемикає на свою мову і ніколи не вмикає Caps
        if (vk == 0x14 && CapsLang != 0)
        {
            if (!repeat) { down.Add(vk); SwitchTo(CapsLang); BufClear(); }
            swallowUp.Add(vk);
            return true;
        }

        if (IsShift(vk) || IsCtrl(vk) || IsAlt(vk))
        {
            if (!repeat)
            {
                tapVk = (down.Count == 0) ? vk : 0;
                tapTime = k.time;
                down.Add(vk);
            }
            return false;
        }
        down.Add(vk);
        tapVk = 0;
        if (IsWin(vk)) return false;

        if (vk == ConvertVk)
        {
            swallowUp.Add(vk);
            if (!repeat) { Thread t = new Thread(DoConvert); t.SetApartmentState(ApartmentState.STA); t.IsBackground = true; t.Start(); }
            return true;
        }

        if (Held(IsCtrl) || Held(IsAlt) || Held(IsWin)) { BufClear(); return false; }

        bool shift = Held(IsShift);
        lastAuto = null;
        lock (BufLock)
        {
            if (vk == 0x08) { if (Buf.Count > 0) Buf.RemoveAt(Buf.Count - 1); }
            else if (vk == 0x20)
            {
                if (Buf.Count > 0)
                {
                    bool first = Buf[Buf.Count - 1].scan != 0x39;
                    Buf.Add(new Rec { scan = 0x39, shift = false });
                    if ((Auto || TypoFix) && first)
                    {
                        List<Rec> snap = new List<Rec>(Buf);
                        Thread t = new Thread(delegate() { AutoCheck(snap); }); t.IsBackground = true; t.Start();
                    }
                }
            }
            else if ((vk >= 0x30 && vk <= 0x5A) || (vk >= 0xBA && vk <= 0xC0) || (vk >= 0xDB && vk <= 0xDF) || vk == 0xE2)
            {
                if (Buf.Count > 0 && Buf[Buf.Count - 1].scan == 0x39) Buf.Clear(); // новий рядок слів
                Buf.Add(new Rec { scan = (ushort)k.scan, shift = shift });
                if (Buf.Count > 80) Buf.RemoveAt(0);
            }
            else Buf.Clear();
        }
        return false;
    }

    // ---------- Виправлення ----------
    static void DoConvert()
    {
        try
        {
            if (Cycle.Count < 2) return;
            List<Rec> b; lock (BufLock) b = new List<Rec>(Buf);
            int cur = CurLang();
            AutoFix la = lastAuto;
            if (b.Count > 0 && la != null && la.orig != null)
            {   // Pause відразу після виправлення опечатки: повернути як було і запам'ятати слово
                lastAuto = null; AddException(la.word, la.srcLang);
                List<INPUT> l = new List<INPUT>();
                for (int i = 0; i < la.newLen; i++) { l.Add(KeyIn(0x08, 0, false, false, false)); l.Add(KeyIn(0x08, 0, true, false, false)); }
                Send(l); TypeRecs(la.orig);
            }
            else if (b.Count > 0 && la != null)
            {   // Pause відразу після автовиправлення: скасувати і запам'ятати слово як виняток
                lastAuto = null; AddException(la.word, la.srcLang); ConvertTypedTo(b, la.srcLang);
            }
            else if (b.Count > 0) ConvertTyped(b, cur); else ConvertSelection(cur);
        }
        catch { }
    }

    static bool WaitLang(int lang)
    {
        for (int i = 0; i < 40; i++) { if (CurLang() == lang) return true; Thread.Sleep(15); }
        return false;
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
        string get_LanguageTag();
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
    static int PauseTarget(int src) { return (MainPause && src != MainLang && Cycle.Contains(MainLang)) ? MainLang : NextLang(src); }
    // Ім'я процесу активного вікна без .exe (швидкий спосіб: викликається з хука на кожне натискання)
    static string FgProcess()
    {
        uint pid; GetWindowThreadProcessId(GetForegroundWindow(), out pid);
        IntPtr h = OpenProcess(0x1000, false, pid); // PROCESS_QUERY_LIMITED_INFORMATION
        if (h == IntPtr.Zero) return "";
        try
        {
            StringBuilder sb = new StringBuilder(1024); int n = sb.Capacity;
            return QueryFullProcessImageName(h, 0, sb, ref n) ? AppName(sb.ToString()) : "";
        }
        finally { CloseHandle(h); }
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
    static void TypoCheck(ISpellCheckerFactory f, List<Rec> b, int cur, string src)
    {
        foreach (char c in src) if (!char.IsLetter(c)) return;
        if (src.Length < 4 || char.IsUpper(src[0]) || (MainNoTypo && cur == MainLang)) return;
        string tag = SpellTag(cur); if (tag == null || !f.IsSupported(tag)) return;
        System.Runtime.InteropServices.ComTypes.IEnumString e = f.CreateSpellChecker(tag).Suggest(src);
        string[] a = new string[1]; string best = null; int bd = 99; int lim = src.Length >= 7 ? 2 : 1;
        for (int i = 0; i < 8 && e.Next(1, a, IntPtr.Zero) == 0; i++)
        {
            string s = a[0];
            if (s.IndexOf(' ') >= 0 || s.IndexOf('-') >= 0) continue;
            int d = Dist(src.ToLowerInvariant(), s.ToLowerInvariant());
            if (d < bd) { bd = d; best = s; }
        }
        if (best == null || bd > lim) { Log("  typo: no close suggestion"); return; }
        lock (BufLock) { if (Buf.Count != b.Count) return; }
        Log("  TYPO -> [" + best + "]");
        lastAuto = new AutoFix { srcLang = cur, word = src, orig = new List<Rec>(b), newLen = best.Length + 1 };
        List<INPUT> l = new List<INPUT>();
        for (int i = 0; i < b.Count; i++) { l.Add(KeyIn(0x08, 0, false, false, false)); l.Add(KeyIn(0x08, 0, true, false, false)); }
        foreach (char c in best + " ") { l.Add(UniIn(c, false)); l.Add(UniIn(c, true)); }
        Send(l);
    }

    // Винятки: слова, які автовиправлення не чіпає (Exceptions.txt, по слову в рядку)
    static string ExcPath = Path.Combine(Dir, "Exceptions.txt");
    // Формат: секції [ALL] [EN] [RU] [UA], під ними слова; слова до першої секції = ALL.
    static readonly string[] ExcNames = { "ALL", "EN", "RU", "UA" };
    static readonly int[] ExcIds = { 0, 0x409, 0x419, 0x422 };
    static Dictionary<int, HashSet<string>> Exc = new Dictionary<int, HashSet<string>>();
    static bool IsException(string w, int lang)
    {
        w = TrimWord(w).ToLowerInvariant(); HashSet<string> h;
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
        for (int i = 0; i < 4; i++)
        {
            sb.Append("[" + ExcNames[i] + "]\r\n");
            List<string> l = new List<string>(Exc[ExcIds[i]]); l.Sort();
            foreach (string w in l) sb.Append(w + "\r\n");
        }
        File.WriteAllText(ExcPath, sb.ToString(), Encoding.UTF8);
    }
    static void LoadExceptions()
    {
        if (!File.Exists(ExcPath)) File.WriteAllText(ExcPath, "[RU]\r\nеще\r\n", Encoding.UTF8);
        Exc = ParseExc(File.ReadAllLines(ExcPath, Encoding.UTF8));
    }
    static void AddException(string w, int lang)
    {
        w = TrimWord(w).ToLowerInvariant();
        if (w.Length == 0 || !Exc.ContainsKey(lang)) return;
        Exc[lang].Add(w); SaveExc();
    }
    static string TrimWord(string w)
    { return w.Trim(' ', '\t', '.', ',', ';', ':', '!', '?', '"', '\'', '(', ')', '-', '/', '\\', '[', ']', '{', '}', '<', '>', '`', '~'); }

    class AutoFix { public int srcLang; public string word; public List<Rec> orig; public int newLen; }
    static AutoFix lastAuto; // останнє автовиправлення, ще не "підтверджене" подальшим набором

    static void ShowExceptions()
    {
        Form f = new Form(); f.Icon = AppIcon(); f.Font = UiFont; f.Text = "Винятки автовиправлення"; f.StartPosition = FormStartPosition.CenterScreen;
        f.ClientSize = new Size(300, 360); f.FormBorderStyle = FormBorderStyle.FixedDialog; f.MaximizeBox = false; f.MinimizeBox = false;
        Label lb = new Label(); lb.Text = "Слова, які не чіпати (по одному в рядку).\r\nМова - у якій розкладці слово набране."; lb.SetBounds(10, 8, 280, 34); f.Controls.Add(lb);
        TabControl tc = new TabControl(); tc.SetBounds(10, 46, 280, 262); f.Controls.Add(tc);
        string[] titles = { "Усі мови", "EN", "RU", "UA" };
        TextBox[] tbs = new TextBox[4];
        for (int i = 0; i < 4; i++)
        {
            TabPage tp = new TabPage(titles[i]); tc.TabPages.Add(tp);
            TextBox tb = new TextBox(); tb.Multiline = true; tb.ScrollBars = ScrollBars.Vertical; tb.AcceptsReturn = true; tb.Dock = DockStyle.Fill;
            List<string> l = new List<string>(Exc[ExcIds[i]]); l.Sort();
            tb.Text = string.Join("\r\n", l.ToArray()); tb.Select(0, 0); tp.Controls.Add(tb); tbs[i] = tb;
        }
        Button ok = new Button(); ok.Text = "OK"; ok.SetBounds(130, 320, 76, 28); f.Controls.Add(ok);
        Button no = new Button(); no.Text = "Скасувати"; no.SetBounds(212, 320, 76, 28); no.DialogResult = DialogResult.Cancel; f.Controls.Add(no);
        f.CancelButton = no;
        ok.Click += delegate
        {
            string[] all = new string[0]; List<string> lines = new List<string>();
            for (int i = 0; i < 4; i++) { lines.Add("[" + ExcNames[i] + "]"); lines.AddRange(tbs[i].Text.Split('\n')); }
            Exc = ParseExc(lines.ToArray()); SaveExc(); f.DialogResult = DialogResult.OK;
        };
        f.TopMost = true; f.ShowDialog(); f.Dispose();
    }

    static void ShowApps()
    {
        Form f = new Form(); f.Icon = AppIcon(); f.Font = UiFont; f.Text = "Програми без автоперемикання"; f.StartPosition = FormStartPosition.CenterScreen;
        f.ClientSize = new Size(300, 360); f.FormBorderStyle = FormBorderStyle.FixedDialog; f.MaximizeBox = false; f.MinimizeBox = false;
        Label lb = new Label(); lb.Text = "Тут мова сама не перемикається.\r\nВиберіть запущену, впишіть ім'я або вкажіть exe."; lb.SetBounds(10, 8, 280, 34); f.Controls.Add(lb);
        ComboBox cb = new ComboBox(); cb.SetBounds(10, 48, 192, 24); f.Controls.Add(cb);
        List<string> run = new List<string>();
        foreach (Process p in Process.GetProcesses())
        {
            try { string a = p.ProcessName.ToLowerInvariant(); if (p.MainWindowHandle != IntPtr.Zero && p.Id != Process.GetCurrentProcess().Id && !run.Contains(a)) run.Add(a); }
            catch { }
        }
        run.Sort(); cb.Items.AddRange(run.ToArray());
        Button add = new Button(); add.Text = "Додати"; add.SetBounds(212, 46, 78, 28); f.Controls.Add(add);
        ListBox ls = new ListBox(); ls.SetBounds(10, 80, 280, 230); ls.SelectionMode = SelectionMode.MultiExtended; ls.Sorted = true; f.Controls.Add(ls);
        ls.Items.AddRange(NoSwitchApps);
        Action<string> put = delegate(string s) { string a = AppName(s); if (a.Length > 0 && !ls.Items.Contains(a)) ls.Items.Add(a); };
        add.Click += delegate { put(cb.Text); cb.Text = ""; };
        Button br = new Button(); br.Text = "Файл..."; br.SetBounds(10, 320, 68, 28); f.Controls.Add(br);
        br.Click += delegate
        {
            using (OpenFileDialog d = new OpenFileDialog())
            {
                d.Filter = "Програми (*.exe)|*.exe"; d.Multiselect = true;
                if (d.ShowDialog(f) == DialogResult.OK) foreach (string x in d.FileNames) put(x);
            }
        };
        Button del = new Button(); del.Text = "Видалити"; del.SetBounds(82, 320, 72, 28); f.Controls.Add(del);
        del.Click += delegate { while (ls.SelectedIndices.Count > 0) ls.Items.RemoveAt(ls.SelectedIndices[0]); };
        ls.KeyDown += delegate(object o, KeyEventArgs e) { if (e.KeyCode == Keys.Delete) del.PerformClick(); };
        Button ok = new Button(); ok.Text = "OK"; ok.SetBounds(158, 320, 56, 28); f.Controls.Add(ok);
        Button no = new Button(); no.Text = "Скасувати"; no.SetBounds(218, 320, 76, 28); no.DialogResult = DialogResult.Cancel; f.Controls.Add(no);
        f.CancelButton = no;
        cb.Enter += delegate { f.AcceptButton = add; };
        cb.Leave += delegate { f.AcceptButton = ok; };
        ok.Click += delegate
        {
            put(cb.Text); // вписане, але не додане кнопкою
            string[] a = new string[ls.Items.Count]; ls.Items.CopyTo(a, 0);
            NoSwitchApps = ParseApps(a); SaveCfg(); f.DialogResult = DialogResult.OK;
        };
        f.TopMost = true; f.ShowDialog(); f.Dispose();
    }

    static string SpellTag(int lang) { return lang == 0x409 ? "en-US" : lang == 0x419 ? "ru-RU" : lang == 0x422 ? "uk-UA" : null; }

    static string BufToText(List<Rec> b, int count, int lang)
    {
        IntPtr h = FindHkl(lang); StringBuilder sb = new StringBuilder();
        for (int i = 0; i < count; i++)
        {
            Rec r = b[i]; uint vk = MapVirtualKeyEx(r.scan, 3, h);
            byte[] ks = new byte[256]; if (r.shift) ks[0x10] = 0x80;
            StringBuilder o = new StringBuilder(8);
            if (ToUnicodeEx(vk, r.scan, ks, o, 8, 4, h) == 1) sb.Append(o[0]); else sb.Append('?');
        }
        return sb.ToString();
    }

    // true - слово правильне (або перевірити не можемо / нема літер)
    static bool WordOk(ISpellCheckerFactory f, string w, int lang, out bool hasLetters)
    {
        w = w.Trim(' ', '.', ',', ';', ':', '!', '?', '"', '\'', '(', ')', '-', '/', '\\', '[', ']', '{', '}', '<', '>', '`', '~');
        hasLetters = false; foreach (char c in w) if (char.IsLetter(c)) hasLetters = true;
        string tag = SpellTag(lang);
        if (!hasLetters || tag == null || !f.IsSupported(tag)) return true;
        object e; return f.CreateSpellChecker(tag).Check(w).Next(out e) != 0;
    }

    // Журнал рішень автовиправлення: створіть порожній файл KeylaPlus.debug поруч з exe (пише KeylaPlus.log)
    static void Log(string s)
    {
        try { if (File.Exists(Path.Combine(Dir, "KeylaPlus.debug"))) File.AppendAllText(Path.Combine(Dir, "KeylaPlus.log"), DateTime.Now.ToString("HH:mm:ss ") + s + "\r\n", Encoding.UTF8); } catch { }
    }

    static void AutoCheck(List<Rec> b)
    {
        Thread.Sleep(40);
        try
        {
            int n = b.Count - 1; // без пробілу в кінці
            int cur = CurLang();
            Log("word len=" + n + " lang=" + cur.ToString("X3") + " text=[" + BufToText(b, n, cur) + "]");
            if (n < 3) return;
            if (!Cycle.Contains(cur)) { Log("  skip: language not in cycle"); return; }
            if (SkipSecure)
            {
                string app = FgProcess();
                if (Array.IndexOf(NoAutoApps, app) >= 0) { Log("  skip: app " + app); return; }
                if (PasswordFocused()) { Log("  skip: password field"); return; }
            }
            ISpellCheckerFactory f = (ISpellCheckerFactory)Activator.CreateInstance(Type.GetTypeFromCLSID(new Guid("7AB36653-1796-484B-BDFA-E74F1DB7C1DC")));
            string src = BufToText(b, n, cur);
            foreach (char c in src) if (char.IsDigit(c)) return;
            if (IsException(src, cur)) { Log("  skip: exception"); return; }
            bool hl;
            if (WordOk(f, src, cur, out hl)) { Log("  skip: word ok in current language"); return; }
            bool noSwitch = FgNoSwitch();
            if (noSwitch) Log("  no auto switch in this app");
            foreach (int lang in Prio())
            {
                if (lang == cur || !Auto || noSwitch) continue;
                string t = BufToText(b, n, lang);
                if (WordOk(f, t, lang, out hl) && hl)
                {
                    lock (BufLock) { if (Buf.Count != b.Count) return; } // користувач уже друкує далі
                    Log("  FIX -> " + lang.ToString("X3") + " [" + t + "]");
                    lastAuto = new AutoFix { srcLang = cur, word = src };
                    ConvertTypedTo(b, lang); return;
                }
            }
            if (TypoFix) TypoCheck(f, b, cur, src);
        }
        catch { }
    }

    static void ConvertTyped(List<Rec> b, int cur) { ConvertTypedTo(b, PauseTarget(cur)); }

    static void ConvertTypedTo(List<Rec> b, int target)
    {
        List<INPUT> l = new List<INPUT>();
        for (int i = 0; i < b.Count; i++) { l.Add(KeyIn(0x08, 0, false, false, false)); l.Add(KeyIn(0x08, 0, true, false, false)); }
        Send(l);
        SwitchTo(target);
        WaitLang(target);
        Thread.Sleep(30);
        TypeRecs(b);
    }

    static void TypeRecs(List<Rec> b)
    {
        List<INPUT> l = new List<INPUT>();
        foreach (Rec r in b)
        {
            if (r.shift) l.Add(KeyIn(0, 0x2A, false, true, false));
            l.Add(KeyIn(0, r.scan, false, true, false));
            l.Add(KeyIn(0, r.scan, true, true, false));
            if (r.shift) l.Add(KeyIn(0, 0x2A, true, true, false));
        }
        Send(l);
    }

    static void ConvertSelection(int cur)
    {
        string old = null;
        try { if (Clipboard.ContainsText()) old = Clipboard.GetText(); } catch { }
        const string mark = "\u0001keyla-plus-mark";
        try { Clipboard.SetText(mark); } catch { return; }
        Combo(0x11, 0x43); // Ctrl+C
        string got = null;
        for (int i = 0; i < 25; i++)
        {
            Thread.Sleep(20);
            try { if (Clipboard.ContainsText()) { string t = Clipboard.GetText(); if (t != mark) { got = t; break; } } } catch { }
        }
        if (string.IsNullOrEmpty(got)) { Restore(old); return; }
        int src = DetectLang(got, cur);
        int target = PauseTarget(src);
        string res = ConvertText(got, src, target);
        try { Clipboard.SetText(res); } catch { Restore(old); return; }
        Combo(0x11, 0x56); // Ctrl+V
        Thread.Sleep(200);
        Restore(old);
        SwitchTo(target);
    }
    static void Restore(string old)
    {
        try { if (old != null) Clipboard.SetText(old); else Clipboard.Clear(); } catch { }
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
            byte[] ks = new byte[256]; if (st == 1) ks[0x10] = 0x80;
            StringBuilder o = new StringBuilder(8);
            int rc = ToUnicodeEx(vk, MapVirtualKeyEx(vk, 0, hd), ks, o, 8, 4, hd);
            if (rc == 1) sb.Append(o[0]); else sb.Append(c);
        }
        return sb.ToString();
    }

    // ---------- Іконка в треї ----------
    static NotifyIcon tray; static Icon curIcon; static int shownLang = -1;
    static Icon MakeIcon(string text, Color bg)
    {
        using (Bitmap b = new Bitmap(16, 16))
        using (Graphics g = Graphics.FromImage(b))
        {
            g.Clear(bg); g.TextRenderingHint = TextRenderingHint.SingleBitPerPixelGridFit;
            using (Font f = new Font("Segoe UI", 7.5f, FontStyle.Bold))
            {
                StringFormat sf = new StringFormat(); sf.Alignment = StringAlignment.Center; sf.LineAlignment = StringAlignment.Center;
                g.DrawString(text, f, Brushes.White, new RectangleF(0, 0, 16, 16), sf);
            }
            IntPtr h = b.GetHicon(); Icon ic = (Icon)Icon.FromHandle(h).Clone(); DestroyIcon(h); return ic;
        }
    }
    // Фоново стежить за фокусом: коли він потрапляє в поле пароля - вмикає головну мову (один раз за вхід)
    static void PwdLoop()
    {
        bool was = false;
        while (true)
        {
            Thread.Sleep(400);
            try
            {
                if (!PwdSwitch || FgNoSwitch()) { was = false; continue; }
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
            IntPtr h = b.GetHicon(); Icon ic = (Icon)Icon.FromHandle(h).Clone(); DestroyIcon(h); return ic;
        }
    }

    static void UpdateTray()
    {
        int l = CurLang();
        if (l == shownLang) return;
        shownLang = l;
        string t; Color c;
        switch (l)
        {
            case 0x409: t = "EN"; c = Color.FromArgb(40, 90, 170); break;
            case 0x419: t = "RU"; c = Color.FromArgb(170, 50, 50); break;
            case 0x422: t = "UA"; c = Color.FromArgb(200, 150, 0); break;
            default: t = l.ToString("X3"); c = Color.Gray; break;
        }
        Icon old = curIcon; curIcon = (TrayFlags && (l == 0x409 || l == 0x419 || l == 0x422)) ? MakeFlag(l) : MakeIcon(t, c); tray.Icon = curIcon; if (old != null) old.Dispose();
        tray.Text = "KeylaPlus: " + t;
    }

    const string RunKey = @"Software\Microsoft\Windows\CurrentVersion\Run";
    static bool AutoStart()
    {
        using (RegistryKey k = Registry.CurrentUser.OpenSubKey(RunKey)) return k != null && k.GetValue("KeylaPlus") != null;
    }
    static void SetAutoStart(bool on)
    {
        using (RegistryKey k = Registry.CurrentUser.OpenSubKey(RunKey, true))
        { if (on) k.SetValue("KeylaPlus", "\"" + Application.ExecutablePath + "\""); else k.DeleteValue("KeylaPlus", false); }
    }

    [STAThread]
    static void Main()
    {
        bool created;
        Mutex mx = new Mutex(true, "KeylaPlus_single_instance", out created);
        if (!created) return;
        Application.EnableVisualStyles();
        Application.SetCompatibleTextRenderingDefault(false);
        LoadCfg(); LoadExceptions();

        if ((GetKeyState(0x14) & 1) != 0 && CapsLang != 0) Tap(0x14); // вимкнути вже ввімкнений Caps

        IntPtr mod = GetModuleHandle(Process.GetCurrentProcess().MainModule.ModuleName);
        hKb = SetWindowsHookEx(13, kbProc, mod, 0);
        hMs = SetWindowsHookEx(14, msProc, mod, 0);

        Thread pw = new Thread(PwdLoop); pw.IsBackground = true; pw.Start();
        tray = new NotifyIcon(); tray.Visible = true;
        ContextMenuStrip menu = new ContextMenuStrip();
        ToolStripMenuItem auto = new ToolStripMenuItem("Автозапуск"); auto.Checked = AutoStart();
        auto.Click += delegate { SetAutoStart(!auto.Checked); auto.Checked = AutoStart(); };
        menu.Items.Add(auto);
        menu.Items.Add("Налаштування...", null, delegate { ShowSettings(); });
        menu.Items.Add("Програми без автоперемикання...", null, delegate { ShowApps(); });
        menu.Items.Add("Відкрити ini", null, delegate { Process.Start("notepad.exe", "\"" + IniPath + "\""); });
        menu.Items.Add("Перезапустити", null, delegate { Process.Start(Application.ExecutablePath); tray.Visible = false; Environment.Exit(0); });
        menu.Items.Add(new ToolStripSeparator());
        menu.Items.Add("Вихід", null, delegate { tray.Visible = false; Application.Exit(); });
        tray.ContextMenuStrip = menu;

        System.Windows.Forms.Timer tm = new System.Windows.Forms.Timer(); tm.Interval = 150;
        tm.Tick += delegate { UpdateTray(); }; tm.Start();
        UpdateTray();

        Application.Run();
        UnhookWindowsHookEx(hKb); UnhookWindowsHookEx(hMs);
        GC.KeepAlive(mx);
    }
}
