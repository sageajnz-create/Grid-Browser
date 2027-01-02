(() => {
    const THEME_ALIASES = { matrix: 'emerald', amber: 'crimson', frost: 'midnight' };
    const THEMES = {
        arcade:   { name: 'Classic Arcade', chars: '·•◦◇✦○+*:',      c1: '#df7d44', c2: '#52b8ae', light1: '#a34717', light2: '#126862', bg: '#0c0d10', lightBg: '#dcd6c8', mode: 'wave',   cursor: 'cassette', trail: 'ribbon' },
        cyber:    { name: 'Cyber Neon',     chars: '░▒▓◈△◇╱╲+*·',   c1: '#cc6d9b', c2: '#4aaeb8', light1: '#8f3060', light2: '#186470', bg: '#0d0b12', lightBg: '#dad4da', mode: 'wave',   cursor: 'neon',     trail: 'sparks' },
        emerald:  { name: 'Retro Matrix',   chars: '01ｱｲｳｴｶｷｻｼ*:·', c1: '#5ba87f', c2: '#a8b55c', light1: '#226646', light2: '#54661e', bg: '#090e0c', lightBg: '#d4dad3', mode: 'rain',   cursor: 'pixel',    trail: 'glyphs' },
        crimson:  { name: 'Ghost Crimson',  chars: '✦*+~°·^•',       c1: '#c96266', c2: '#cfa04e', light1: '#942b33', light2: '#8a5e18', bg: '#110b0c', lightBg: '#dcd3d1', mode: 'embers', cursor: 'neon',     trail: 'stardust' },
        midnight: { name: 'Stealth Slate',  chars: '+·-|/\\○□',      c1: '#5c9cc4', c2: '#a6aeb8', light1: '#1d5b82', light2: '#464e59', bg: '#0b0c0f', lightBg: '#d5d8dc', mode: 'grid',   cursor: 'reticle',  trail: 'constellation' },
    };

    const CURSOR_STYLES = ['theme', 'cassette', 'reticle', 'pixel', 'neon', 'dot', 'system'];
    const CURSOR_SIZES = { small: 20, medium: 26, large: 32 };
    const TRAIL_STYLES = ['theme', 'ribbon', 'sparks', 'glyphs', 'constellation', 'pixel', 'rings', 'stardust', 'off'];
    const TRAIL_TRIGGERS = ['always', 'drag', 'click'];
    const TRAIL_INTENSITIES = { subtle: 0.62, medium: 1.0, bold: 1.45 };
    const TRAIL_COLORS = ['theme', 'accent', 'accent2', 'rainbow'];

    function canonicalTheme(raw) {
        const k = String(raw || 'arcade').trim().toLowerCase();
        const mapped = THEME_ALIASES[k] || k;
        return THEMES[mapped] ? mapped : 'arcade';
    }

    function validHex(raw) {
        const s = String(raw || '').trim();
        if (/^#[0-9a-fA-F]{6}$/.test(s)) return s.toLowerCase();
        return '';
    }

    function hexToRgb(hex) {
        const clean = validHex(hex);
        if (!clean) return [82, 184, 174];
        return [
            parseInt(clean.slice(1, 3), 16),
            parseInt(clean.slice(3, 5), 16),
            parseInt(clean.slice(5, 7), 16),
        ];
    }

    function hexToRgba(hex, alpha) {
        const [r, g, b] = hexToRgb(hex);
        return `rgba(${r}, ${g}, ${b}, ${alpha})`;
    }

    function clampByte(n) {
        return Math.max(0, Math.min(255, Math.round(n)));
    }

    function shiftHex(hex, delta) {
        const [r, g, b] = hexToRgb(hex);
        const nr = clampByte(r + delta);
        const ng = clampByte(g + delta);
        const nb = clampByte(b + delta);
        return `#${nr.toString(16).padStart(2, '0')}${ng.toString(16).padStart(2, '0')}${nb.toString(16).padStart(2, '0')}`;
    }

    function resolveColorMode(mode) {
        const m = String(mode || 'dark').toLowerCase();
        if (m === 'system') {
            return window.matchMedia && window.matchMedia('(prefers-color-scheme: light)').matches ? 'light' : 'dark';
        }
        return m === 'light' ? 'light' : 'dark';
    }

    function resolveConfig(themeObj) {
        const t = themeObj || {};
        const themeKey = canonicalTheme(t.theme_accent);
        const preset = THEMES[themeKey];
        const colorMode = resolveColorMode(t.theme_mode);
        const isLight = colorMode === 'light';
        const customAccent = validHex(t.custom_accent);
        const customAccent2 = validHex(t.custom_accent_2);
        const customBg = validHex(t.custom_bg);
        const accent = customAccent || (isLight ? preset.light1 : preset.c1);
        const accent2 = customAccent2 || (isLight ? preset.light2 : preset.c2);
        const bg = customBg || (isLight ? preset.lightBg : preset.bg);
        const rawCur = String(t.cursor_style || 'theme').toLowerCase();
        const cursorChoice = CURSOR_STYLES.includes(rawCur) ? rawCur : 'theme';
        const cursorStyle = cursorChoice === 'theme' ? preset.cursor : cursorChoice;
        const rawSize = String(t.cursor_size || 'medium').toLowerCase();
        const cursorSize = CURSOR_SIZES[rawSize] ? rawSize : 'medium';
        const rawTrail = String(t.trail_style || 'theme').toLowerCase();
        const trailChoice = TRAIL_STYLES.includes(rawTrail) ? rawTrail : 'theme';
        const trailStyle = trailChoice === 'theme' ? preset.trail : trailChoice;
        const rawTrig = String(t.trail_trigger || 'always').toLowerCase();
        const trailTrigger = TRAIL_TRIGGERS.includes(rawTrig) ? rawTrig : 'always';
        const rawInt = String(t.trail_intensity || 'medium').toLowerCase();
        const trailIntensity = TRAIL_INTENSITIES[rawInt] ? rawInt : 'medium';
        const rawCol = String(t.trail_color || 'theme').toLowerCase();
        const trailColor = TRAIL_COLORS.includes(rawCol) ? rawCol : 'theme';

        return {
            themeKey,
            colorMode,
            isLight,
            crtEnabled: t.crt_enabled !== false,
            customAccent,
            customAccent2,
            customBg,
            accent,
            accent2,
            bg,
            ink: isLight ? '#191714' : '#e8e2d4',
            chars: preset.chars,
            bgMode: preset.mode,
            cursorChoice,
            cursorStyle,
            cursorSize,
            cursorPx: CURSOR_SIZES[cursorSize],
            cursorOnWeb: t.cursor_on_web !== false,
            trailChoice,
            trailStyle,
            trailTrigger,
            trailIntensity,
            trailScale: TRAIL_INTENSITIES[trailIntensity],
            trailColor,
        };
    }

    function applyThemePalette(themeObj) {
        const cfg = resolveConfig(themeObj);
        const root = document.documentElement;
        root.setAttribute('data-theme', cfg.themeKey);
        root.setAttribute('data-mode', cfg.colorMode);
        root.classList.toggle('no-crt', !cfg.crtEnabled);

        if (cfg.customAccent) {
            root.style.setProperty('--accent', cfg.customAccent);
            root.style.setProperty('--accent-soft', hexToRgba(cfg.customAccent, cfg.isLight ? 0.12 : 0.16));
            root.style.setProperty('--accent-bd', hexToRgba(cfg.customAccent, cfg.isLight ? 0.44 : 0.50));
            root.style.setProperty('--mark-bg', hexToRgba(cfg.customAccent, cfg.isLight ? 0.18 : 0.24));
        } else {
            ['--accent', '--accent-soft', '--accent-bd', '--mark-bg'].forEach(v => root.style.removeProperty(v));
        }

        if (cfg.customAccent2) {
            root.style.setProperty('--accent-2', cfg.customAccent2);
            root.style.setProperty('--accent-2-soft', hexToRgba(cfg.customAccent2, cfg.isLight ? 0.12 : 0.16));
            root.style.setProperty('--accent-2-bd', hexToRgba(cfg.customAccent2, cfg.isLight ? 0.44 : 0.48));
            root.style.setProperty('--rule-hi', hexToRgba(cfg.customAccent2, 0.44));
        } else {
            ['--accent-2', '--accent-2-soft', '--accent-2-bd', '--rule-hi'].forEach(v => root.style.removeProperty(v));
        }

        if (cfg.customBg) {
            const cVoid = cfg.customBg;
            const cChassis = shiftHex(cVoid, cfg.isLight ? 8 : 5);
            const cPanel = shiftHex(cVoid, cfg.isLight ? 15 : 12);
            const cPanelHi = shiftHex(cVoid, cfg.isLight ? -6 : 21);
            root.style.setProperty('--c-void', cVoid);
            root.style.setProperty('--c-chassis', cChassis);
            root.style.setProperty('--c-panel', cPanel);
            root.style.setProperty('--c-panel-hi', cPanelHi);
            root.style.setProperty('--c-header', hexToRgba(cChassis, cfg.isLight ? 0.94 : 0.92));
        } else {
            ['--c-void', '--c-chassis', '--c-panel', '--c-panel-hi', '--c-header'].forEach(v => root.style.removeProperty(v));
        }

        return cfg;
    }

    function svgUri(svg) {
        return `data:image/svg+xml,${encodeURIComponent(svg.trim())}`;
    }

    const CURSOR_VAR_MAP = [
        ['default', 'd', 'auto'],
        ['pointer', 'p', 'pointer'],
        ['text', 't', 'text'],
        ['vertical-text', 'vt', 'vertical-text'],
        ['grab', 'g', 'grab'],
        ['grabbing', 'gb', 'grabbing'],
        ['wait', 'w', 'wait'],
        ['progress', 'pr', 'progress'],
        ['not-allowed', 'na', 'not-allowed'],
        ['move', 'm', 'move'],
        ['crosshair', 'ch', 'crosshair'],
        ['ew-resize', 'ew', 'ew-resize'],
        ['ns-resize', 'ns', 'ns-resize'],
        ['nwse-resize', 'nwse', 'nwse-resize'],
        ['nesw-resize', 'nesw', 'nesw-resize'],
        ['zoom-in', 'zi', 'zoom-in'],
        ['zoom-out', 'zo', 'zoom-out'],
        ['help', 'h', 'help'],
        ['copy', 'cp', 'copy'],
    ];

    const CURSOR_KEYWORD_MAP = {
        auto: 'default',
        default: 'default',
        'context-menu': 'default',
        pointer: 'pointer',
        text: 'text',
        'vertical-text': 'vertical-text',
        grab: 'grab',
        grabbing: 'grabbing',
        wait: 'wait',
        progress: 'progress',
        'not-allowed': 'not-allowed',
        'no-drop': 'not-allowed',
        move: 'move',
        'all-scroll': 'move',
        crosshair: 'crosshair',
        cell: 'crosshair',
        'ew-resize': 'ew-resize',
        'e-resize': 'ew-resize',
        'w-resize': 'ew-resize',
        'col-resize': 'ew-resize',
        'ns-resize': 'ns-resize',
        'n-resize': 'ns-resize',
        's-resize': 'ns-resize',
        'row-resize': 'ns-resize',
        'nwse-resize': 'nwse-resize',
        'nw-resize': 'nwse-resize',
        'se-resize': 'nwse-resize',
        'nesw-resize': 'nesw-resize',
        'ne-resize': 'nesw-resize',
        'sw-resize': 'nesw-resize',
        'zoom-in': 'zoom-in',
        'zoom-out': 'zoom-out',
        help: 'help',
        copy: 'copy',
        alias: 'copy',
    };

    function buildCursorSvgs(style, size, accent, accent2, bg, ink) {
        const s = Math.max(18, Math.min(32, size || 26));
        const a = accent || '#df7d44';
        const b = accent2 || '#52b8ae';
        const fillBg = bg || '#0c0d10';
        const k = ink || '#e8e2d4';
        const scale = s / 26;
        const h = (n) => Math.max(0, Math.min(s - 1, Math.round(n * scale)));
        const isPixel = style === 'pixel';
        const crisp = isPixel ? ' shape-rendering="crispEdges"' : '';
        const wrap = (inner) => svgUri(`<svg xmlns="http://www.w3.org/2000/svg" width="${s}" height="${s}" viewBox="0 0 26 26"${crisp}>${inner}</svg>`);
        const entry = (inner, hx, hy) => ({ u: wrap(inner), x: h(hx), y: h(hy) });

        let defBody, dx, dy, ptr;
        if (style === 'reticle') {
            defBody = `<circle cx="13" cy="13" r="7" fill="none" stroke="${fillBg}" stroke-width="3.2"/><circle cx="13" cy="13" r="7" fill="none" stroke="${a}" stroke-width="1.8"/><line x1="13" y1="2" x2="13" y2="8" stroke="${b}" stroke-width="1.8"/><line x1="13" y1="18" x2="13" y2="24" stroke="${b}" stroke-width="1.8"/><line x1="2" y1="13" x2="8" y2="13" stroke="${b}" stroke-width="1.8"/><line x1="18" y1="13" x2="24" y2="13" stroke="${b}" stroke-width="1.8"/><circle cx="13" cy="13" r="2" fill="${k}"/>`;
            dx = 13; dy = 13;
            ptr = entry(`<circle cx="13" cy="13" r="8" fill="${a}" fill-opacity="0.24" stroke="${fillBg}" stroke-width="3.2"/><circle cx="13" cy="13" r="8" fill="none" stroke="${b}" stroke-width="2"/><polygon points="13,5 15.5,10.5 21,13 15.5,15.5 13,21 10.5,15.5 5,13 10.5,10.5" fill="none" stroke="${a}" stroke-width="1.4"/><circle cx="13" cy="13" r="2.2" fill="${k}"/>`, 13, 13);
        } else if (style === 'pixel') {
            defBody = `<path d="M3 2h4v3h3v3h3v3h3v3h3v4h-6v4h-3v-4H7v3H3z" fill="${fillBg}"/><path d="M4 3h2v3h3v3h3v3h3v3h3v2h-6v4h-1v-4H6v3H4z" fill="${b}"/><rect x="4" y="3" width="2" height="2" fill="${a}"/>`;
            dx = 4; dy = 3;
            ptr = entry(`<path d="M7 1h4v7h3v1h3v1h3v2h2v7h-1v3h-2v2H9v-2H7v-2H5v-2H3v-4h2v-1h2z" fill="${fillBg}"/><path d="M8 2h2v9h1V9h2v2h1v-1h2v2h1v-1h2v2h1v6h-1v2h-2v1h-7v-2H8v-2H6v-2H4v-2h2v2h2z" fill="${b}"/><rect x="8" y="2" width="2" height="2" fill="${a}"/><rect x="10" y="13" width="7" height="7" fill="${a}"/>`, 9, 2);
        } else if (style === 'neon') {
            defBody = `<path d="M4 3L20 12L12.5 14L10 21.5Z" fill="${fillBg}" stroke="${b}" stroke-width="2" stroke-linejoin="round"/><path d="M6.2 5.7L17.2 11.9L11.6 13.4L9.9 18.6Z" fill="${a}" fill-opacity="0.88"/>`;
            dx = 4; dy = 3;
            ptr = entry(`<path d="M9 2a2 2 0 0 1 2 2v6.2h1.2a2 2 0 0 1 1.9 1.2h1a2 2 0 0 1 1.9 1.2h.9a2 2 0 0 1 2 2v3.6c0 3.2-2.2 5.8-5.4 5.8h-3.6c-2.2 0-3.9-1.2-5.1-3.1l-2.8-4.5a1.8 1.8 0 0 1 2.9-2.1L7 15.5V4a2 2 0 0 1 2-2Z" fill="${fillBg}" stroke="${b}" stroke-width="1.8" stroke-linejoin="round"/><path d="M9 4v11.5M12.2 11.5v3.5M15 12.6v2.8M17.8 13.8v2.4" stroke="${a}" stroke-width="1.4" stroke-linecap="round"/><circle cx="9" cy="4" r="1.4" fill="${k}"/>`, 9, 2);
        } else if (style === 'dot') {
            defBody = `<circle cx="13" cy="13" r="6.5" fill="none" stroke="${fillBg}" stroke-width="3.2"/><circle cx="13" cy="13" r="6.5" fill="none" stroke="${a}" stroke-width="1.8"/><circle cx="13" cy="13" r="2.8" fill="${b}"/>`;
            dx = 13; dy = 13;
            ptr = entry(`<circle cx="13" cy="13" r="8.5" fill="${b}" fill-opacity="0.22" stroke="${fillBg}" stroke-width="3.4"/><circle cx="13" cy="13" r="8.5" fill="none" stroke="${b}" stroke-width="2"/><circle cx="13" cy="13" r="3.4" fill="${a}"/>`, 13, 13);
        } else {
            defBody = `<path d="M3 3L19.5 10.5L12.2 13L9.8 20.5Z" fill="${fillBg}" stroke="${k}" stroke-width="1.6" stroke-linejoin="round"/><path d="M5.4 5.4L16.3 10.4L11 12.2L9.3 17.4Z" fill="${a}"/><rect x="14.5" y="15.5" width="4" height="4" rx="0.8" fill="${b}" stroke="${fillBg}" stroke-width="1"/>`;
            dx = 3; dy = 3;
            ptr = entry(`<path d="M9 2a2 2 0 0 1 2 2v6.2h1.2a2 2 0 0 1 1.9 1.2h1a2 2 0 0 1 1.9 1.2h.9a2 2 0 0 1 2 2v3.6c0 3.2-2.2 5.8-5.4 5.8h-3.6c-2.2 0-3.9-1.2-5.1-3.1l-2.8-4.5a1.8 1.8 0 0 1 2.9-2.1L7 15.5V4a2 2 0 0 1 2-2Z" fill="${a}" stroke="${fillBg}" stroke-width="1.8" stroke-linejoin="round"/><rect x="8.8" y="19.2" width="7.2" height="2.6" rx="0.9" fill="${b}" stroke="${fillBg}" stroke-width="0.9"/><circle cx="9" cy="4.2" r="1.2" fill="${k}"/>`, 9, 2);
        }

        const badgeBg = isPixel
            ? `<rect x="14" y="14" width="11" height="11" fill="${fillBg}"/><rect x="15" y="15" width="9" height="9" fill="${fillBg}" stroke="${b}" stroke-width="1.5"/>`
            : `<circle cx="19.5" cy="19.5" r="5.2" fill="${fillBg}" stroke="${b}" stroke-width="1.4"/>`;
        const progress = entry(`${defBody}${badgeBg}${isPixel
            ? `<rect x="17" y="17" width="3" height="2" fill="${a}"/><rect x="20" y="19" width="2" height="3" fill="${k}"/>`
            : `<path d="M19.5 16.5 A3 3 0 0 1 22.5 19.5" fill="none" stroke="${a}" stroke-width="1.9" stroke-linecap="round"/><circle cx="19.5" cy="19.5" r="1.1" fill="${k}"/>`}`, dx, dy);
        const help = entry(`${defBody}${badgeBg}${isPixel
            ? `<rect x="17" y="16" width="5" height="1.5" fill="${a}"/><rect x="20.5" y="17" width="1.5" height="2" fill="${a}"/><rect x="18.5" y="18.5" width="2" height="2" fill="${a}"/><rect x="18.5" y="21.5" width="2" height="1.5" fill="${k}"/>`
            : `<path d="M17.9 18.1a1.65 1.65 0 0 1 3.3 0c0 1-1.65 1.2-1.65 2.1" fill="none" stroke="${a}" stroke-width="1.6" stroke-linecap="round"/><circle cx="19.55" cy="22.1" r="0.9" fill="${k}"/>`}`, dx, dy);
        const copy = entry(`${defBody}${badgeBg}${isPixel
            ? `<rect x="18.7" y="16" width="1.6" height="7" fill="${a}"/><rect x="16" y="18.7" width="7" height="1.6" fill="${a}"/>`
            : `<line x1="19.5" y1="16.8" x2="19.5" y2="22.2" stroke="${a}" stroke-width="1.8" stroke-linecap="round"/><line x1="16.8" y1="19.5" x2="22.2" y2="19.5" stroke="${a}" stroke-width="1.8" stroke-linecap="round"/>`}`, dx, dy);

        const textInner = isPixel
            ? `<path d="M8 3h10v4h-3v12h3v4H8v-4h3V7H8z" fill="${fillBg}"/><path d="M9 4h8v2h-3v14h3v2H9v-2h3V6H9z" fill="${b}"/><rect x="12" y="12" width="2" height="2" fill="${a}"/>`
            : `<path d="M9 4.5H17M13 4.5V21.5M9 21.5H17" fill="none" stroke="${fillBg}" stroke-width="4.2" stroke-linecap="round"/><path d="M9 4.5H17M9 21.5H17" fill="none" stroke="${b}" stroke-width="2" stroke-linecap="round"/><line x1="13" y1="4.5" x2="13" y2="21.5" stroke="${a}" stroke-width="2" stroke-linecap="round"/><line x1="10.5" y1="13" x2="15.5" y2="13" stroke="${k}" stroke-width="1.4" stroke-linecap="round"/>`;
        const text = entry(textInner, 13, 13);
        const verticalText = entry(`<g transform="rotate(90 13 13)">${textInner}</g>`, 13, 13);

        const grab = entry(isPixel
            ? `<path d="M6 5h3v2h1V4h3v2h1V4h3v3h1V6h3v10h-1v4h-2v2H8v-2H6v-3H4v-5h2z" fill="${fillBg}"/><path d="M7 6h1v7h1V5h1v7h1V5h1v7h1V7h1v6h1V8h1v8h-1v3h-2v2H9v-2H7v-3H5v-3h2z" fill="${b}"/><rect x="8" y="14" width="7" height="5" fill="${a}"/>`
            : `<path d="M7 12.5V6.8a1.4 1.4 0 0 1 2.8 0V11V4.8a1.4 1.4 0 0 1 2.8 0V11V5.6a1.4 1.4 0 0 1 2.8 0V11.5V8a1.4 1.4 0 0 1 2.8 0v8.2c0 3.4-2.3 5.8-5.6 5.8h-2.1c-2.6 0-4.7-1.5-5.6-3.9L3.5 14a1.4 1.4 0 0 1 2.4-1.4Z" fill="${style === 'neon' ? fillBg : a}" stroke="${style === 'neon' ? b : fillBg}" stroke-width="1.8" stroke-linejoin="round"/><path d="M9.8 10.5v2M12.6 10.5v2M15.4 11v2" stroke="${style === 'neon' ? a : b}" stroke-width="1.4" stroke-linecap="round"/><circle cx="12.6" cy="17.5" r="1.4" fill="${k}"/>`, 13, 13);

        const grabbing = entry(isPixel
            ? `<path d="M5 9h14v2h2v7h-2v3h-2v2H9v-2H7v-2H5v-3H4v-4h1z" fill="${fillBg}"/><path d="M6 10h12v2h2v5h-2v3h-2v1H9v-2H7v-3H5v-3h1z" fill="${a}"/><rect x="8" y="10" width="2" height="4" fill="${b}"/><rect x="11" y="10" width="2" height="4" fill="${b}"/><rect x="14" y="10" width="2" height="4" fill="${b}"/>`
            : `<path d="M7.5 11.2a1.7 1.7 0 0 1 3.4 0v-.6a1.7 1.7 0 0 1 3.4 0v.4a1.65 1.65 0 0 1 3.3 0v1a1.5 1.5 0 0 1 2.4 1.2v3c0 3.3-2.3 5.8-5.6 5.8h-2.8c-2.6 0-4.8-1.6-5.5-4.1L5.2 14.5a1.5 1.5 0 0 1 2.3-1.6Z" fill="${style === 'neon' ? fillBg : b}" stroke="${style === 'neon' ? b : fillBg}" stroke-width="1.8" stroke-linejoin="round"/><path d="M10.9 10.6v3.2M14.3 10.6v3.2M17.5 11.4v2.6" stroke="${a}" stroke-width="1.6" stroke-linecap="round"/><rect x="9.5" y="16.2" width="6.5" height="2.4" rx="1" fill="${a}"/>`, 13, 13);

        const wait = entry(isPixel
            ? `<path d="M5 3h16v4h-2v3h-2v2h-2v2h2v2h2v3h2v4H5v-4h2v-3h2v-2h2v-2H9v-2H7V7H5z" fill="${fillBg}"/><rect x="6" y="4" width="14" height="2" fill="${b}"/><rect x="6" y="20" width="14" height="2" fill="${b}"/><path d="M8 6h10v3h-2v2h-2v4h2v2h2v3H8v-3h2v-2h2v-4h-2V9H8z" fill="${k}"/><path d="M9 7h8v2h-2v1h-4V9H9zM10 18h6v2h-6z" fill="${a}"/>`
            : (style === 'reticle' || style === 'dot'
                ? `<circle cx="13" cy="13" r="8.5" fill="${fillBg}" fill-opacity="0.88" stroke="${b}" stroke-width="2" stroke-dasharray="5 3"/><path d="M13 4.5 A8.5 8.5 0 0 1 21.5 13" fill="none" stroke="${a}" stroke-width="2.6" stroke-linecap="round"/><circle cx="13" cy="13" r="2.3" fill="${k}"/>`
                : `<path d="M7 3.5H19V6.5L15 12V14L19 19.5V22.5H7V19.5L11 14V12L7 6.5Z" fill="${fillBg}" stroke="${b}" stroke-width="1.8" stroke-linejoin="round"/><path d="M9.5 6H16.5L13.6 10.2H12.4Z" fill="${a}"/><path d="M13 15.2L16.5 20H9.5Z" fill="${a}"/><line x1="6" y1="3.5" x2="20" y2="3.5" stroke="${k}" stroke-width="2" stroke-linecap="round"/><line x1="6" y1="22.5" x2="20" y2="22.5" stroke="${k}" stroke-width="2" stroke-linecap="round"/>`), 13, 13);

        const notAllowed = entry(isPixel
            ? `<path d="M8 3h10v2h3v3h2v10h-2v3h-3v2H8v-2H5v-3H3V8h2V5h3z" fill="${fillBg}"/><path d="M9 4h8v2h3v3h2v8h-2v3h-3v2H9v-2H6v-3H4V9h2V6h3z" fill="${a}"/><path d="M9 7h8v2h2v8h-2v2H9v-2H7V9h2z" fill="${fillBg}"/><path d="M7 18h2v-2h2v-2h2v-2h2v-2h2V8h2v2h-2v2h-2v2h-2v2h-2v2H9v2H7z" fill="${b}"/>`
            : `<circle cx="13" cy="13" r="8.5" fill="${fillBg}" fill-opacity="0.78" stroke="${fillBg}" stroke-width="3.6"/><circle cx="13" cy="13" r="8.5" fill="none" stroke="${a}" stroke-width="2.4"/><line x1="7.2" y1="18.8" x2="18.8" y2="7.2" stroke="${fillBg}" stroke-width="4"/><line x1="7.2" y1="18.8" x2="18.8" y2="7.2" stroke="${b}" stroke-width="2.3" stroke-linecap="round"/>`, 13, 13);

        const move = entry(isPixel
            ? `<path d="M13 1l5 5h-3v5h5V8l5 5-5 5v-3h-5v5h3l-5 5-5-5h3v-5H6v3l-5-5 5-5v3h5V6H8z" fill="${fillBg}"/><path d="M13 3l3 3h-2v6h6v-2l3 3-3 3v-2h-6v6h2l-3 3-3-3h2v-6H6v2l-3-3 3-3v2h6V6h-2z" fill="${b}"/><rect x="11.5" y="11.5" width="3" height="3" fill="${a}"/>`
            : `<path d="M13 3V23M3 13H23M13 3L9.5 6.8M13 3L16.5 6.8M13 23L9.5 19.2M13 23L16.5 19.2M3 13L6.8 9.5M3 13L6.8 16.5M23 13L19.2 9.5M23 13L19.2 16.5" fill="none" stroke="${fillBg}" stroke-width="4" stroke-linecap="round" stroke-linejoin="round"/><path d="M13 4.2V21.8M4.2 13H21.8" stroke="${b}" stroke-width="1.9" stroke-linecap="round"/><path d="M13 3L9.5 6.8H16.5ZM13 23L9.5 19.2H16.5ZM3 13L6.8 9.5V16.5ZM23 13L19.2 9.5V16.5Z" fill="${a}"/><circle cx="13" cy="13" r="1.9" fill="${k}"/>`, 13, 13);

        const crosshair = entry(isPixel
            ? `<rect x="11" y="2" width="4" height="8" fill="${fillBg}"/><rect x="11" y="16" width="4" height="8" fill="${fillBg}"/><rect x="2" y="11" width="8" height="4" fill="${fillBg}"/><rect x="16" y="11" width="8" height="4" fill="${fillBg}"/><rect x="12" y="3" width="2" height="6" fill="${a}"/><rect x="12" y="17" width="2" height="6" fill="${a}"/><rect x="3" y="12" width="6" height="2" fill="${a}"/><rect x="17" y="12" width="6" height="2" fill="${a}"/><rect x="11" y="11" width="4" height="4" fill="${fillBg}"/><rect x="12" y="12" width="2" height="2" fill="${b}"/>`
            : `<path d="M13 2V9M13 17V24M2 13H9M17 13H24" stroke="${fillBg}" stroke-width="3.8" stroke-linecap="round"/><circle cx="13" cy="13" r="5" fill="none" stroke="${fillBg}" stroke-width="3"/><circle cx="13" cy="13" r="5" fill="none" stroke="${b}" stroke-width="1.4"/><path d="M13 2.5V9M13 17V23.5M2.5 13H9M17 13H23.5" stroke="${a}" stroke-width="1.9" stroke-linecap="round"/><circle cx="13" cy="13" r="1.6" fill="${k}"/>`, 13, 13);

        const ewInner = isPixel
            ? `<path d="M1 13l6-6v4h4V7h4v4h4V7l6 6-6 6v-4h-4v4h-4v-4H7v4z" fill="${fillBg}"/><path d="M3 13l4-4v3h5V8h2v4h5V9l4 4-4 4v-3h-5v4h-2v-4H7v3z" fill="${a}"/><rect x="12" y="8" width="2" height="10" fill="${b}"/>`
            : `<path d="M3 13H23M3 13L7.5 8.5M3 13L7.5 17.5M23 13L18.5 8.5M23 13L18.5 17.5M13 7.5V18.5" fill="none" stroke="${fillBg}" stroke-width="4.2" stroke-linecap="round" stroke-linejoin="round"/><line x1="5" y1="13" x2="21" y2="13" stroke="${b}" stroke-width="2" stroke-linecap="round"/><line x1="13" y1="7.5" x2="13" y2="18.5" stroke="${k}" stroke-width="1.7" stroke-linecap="round"/><path d="M3 13L7.8 8.4V17.6ZM23 13L18.2 8.4V17.6Z" fill="${a}"/>`;
        const ewResize = entry(ewInner, 13, 13);
        const nsResize = entry(`<g transform="rotate(90 13 13)">${ewInner}</g>`, 13, 13);
        const nwseResize = entry(isPixel
            ? `<path d="M3 3h9l-3 3 11 11 3-3v9h-9l3-3L6 9l-3 3z" fill="${fillBg}"/><path d="M4 4h6l-2 2 12 12 2-2v6h-6l2-2L6 8 4 10z" fill="${a}"/><rect x="11" y="11" width="4" height="4" fill="${b}"/>`
            : `<g transform="rotate(45 13 13)">${ewInner}</g>`, 13, 13);
        const neswResize = entry(isPixel
            ? `<path d="M23 3h-9l3 3L6 17l-3-3v9h9l-3-3L20 9l3 3z" fill="${fillBg}"/><path d="M22 4h-6l2 2L6 18l-2-2v6h6l-2-2L20 8l2 2z" fill="${a}"/><rect x="11" y="11" width="4" height="4" fill="${b}"/>`
            : `<g transform="rotate(-45 13 13)">${ewInner}</g>`, 13, 13);

        const zoomBase = isPixel
            ? `<path d="M6 3h10v2h3v3h2v8h-1v2h4v4h-2v2h-4v-4h-2v1H6v-2H3v-3H1V8h2V5h3z" fill="${fillBg}"/><path d="M7 4h8v2h3v3h2v6h-2v3h-3v2H7v-2H4v-3H2V9h2V6h3z" fill="${b}"/><rect x="6" y="6" width="10" height="10" fill="${fillBg}"/><rect x="17" y="17" width="5" height="5" fill="${a}"/>`
            : `<path d="M16.2 16.2L22.5 22.5" stroke="${fillBg}" stroke-width="5.2" stroke-linecap="round"/><circle cx="11" cy="11" r="7.5" fill="${fillBg}" fill-opacity="0.86" stroke="${fillBg}" stroke-width="3.6"/><line x1="16.2" y1="16.2" x2="22.5" y2="22.5" stroke="${b}" stroke-width="2.6" stroke-linecap="round"/><circle cx="11" cy="11" r="7.2" fill="none" stroke="${b}" stroke-width="2"/>`;
        const zoomIn = entry(`${zoomBase}${isPixel
            ? `<rect x="10" y="7.5" width="2" height="7" fill="${a}"/><rect x="7.5" y="10" width="7" height="2" fill="${a}"/>`
            : `<line x1="11" y1="7.6" x2="11" y2="14.4" stroke="${a}" stroke-width="2" stroke-linecap="round"/><line x1="7.6" y1="11" x2="14.4" y2="11" stroke="${a}" stroke-width="2" stroke-linecap="round"/>`}`, 11, 11);
        const zoomOut = entry(`${zoomBase}${isPixel
            ? `<rect x="7.5" y="10" width="7" height="2" fill="${a}"/>`
            : `<line x1="7.6" y1="11" x2="14.4" y2="11" stroke="${a}" stroke-width="2" stroke-linecap="round"/>`}`, 11, 11);

        const def = entry(defBody, dx, dy);
        return {
            default: def,
            pointer: ptr,
            text,
            'vertical-text': verticalText,
            grab,
            grabbing,
            wait,
            progress,
            'not-allowed': notAllowed,
            move,
            crosshair,
            'ew-resize': ewResize,
            'ns-resize': nsResize,
            'nwse-resize': nwseResize,
            'nesw-resize': neswResize,
            'zoom-in': zoomIn,
            'zoom-out': zoomOut,
            help,
            copy,
            // Backwards-compatible aliases
            def: def.u,
            ptr: ptr.u,
            dx: def.x,
            dy: def.y,
            px: ptr.x,
            py: ptr.y,
        };
    }

    function preloadCursors(svgs, key) {
        if (window.__gridCursorPreloadKey === key) return;
        window.__gridCursorPreloadKey = key;
        if (typeof Image !== 'function') {
            window.__gridCursorCache = [];
            return;
        }
        const cache = [];
        for (const [k] of CURSOR_VAR_MAP) {
            const entry = svgs[k];
            if (entry && entry.u) {
                const img = new Image();
                img.src = entry.u;
                cache.push(img);
            }
        }
        window.__gridCursorCache = cache;
    }

    function teardownCursorMapper() {
        const st = window.__gridCursorState;
        if (st) {
            try {
                if (st.observer) st.observer.disconnect();
                if (st.activeEl && st.activeEl.removeAttribute) st.activeEl.removeAttribute('data-c-m');
                if (st.onOver) document.removeEventListener('pointerover', st.onOver, true);
                if (st.onMove) document.removeEventListener('pointermove', st.onMove, true);
                if (st.onAction) {
                    document.removeEventListener('pointerdown', st.onAction, true);
                    document.removeEventListener('pointerup', st.onAction, true);
                    document.removeEventListener('dragstart', st.onAction, true);
                    document.removeEventListener('dragend', st.onAction, true);
                }
                if (st.onLeave) document.documentElement.removeEventListener('pointerleave', st.onLeave, true);
                if (st.shadowRoots) {
                    st.shadowRoots.forEach(r => {
                        const se = r.getElementById && r.getElementById('grid-cursor-style');
                        if (se) se.remove();
                    });
                    st.shadowRoots.clear();
                }
            } catch (_) {}
            delete window.__gridCursorState;
        }
        delete window.__gridCursorPreloadKey;
        delete window.__gridCursorCache;
    }

    function syncShadowCursorStyles(css) {
        const st = window.__gridCursorState;
        if (!st || !st.shadowRoots) return;
        st.shadowRoots.forEach(root => {
            if (!root || (root.host && !root.host.isConnected)) {
                st.shadowRoots.delete(root);
                return;
            }
            let se = root.getElementById ? root.getElementById('grid-cursor-style') : null;
            if (!se) {
                se = document.createElement('style');
                se.id = 'grid-cursor-style';
                root.appendChild(se);
            }
            if (se.textContent !== css) se.textContent = css;
        });
    }

    function installCursorMapper() {
        if (window.__gridCursorState) return;
        const st = {
            activeEl: null,
            observer: null,
            shadowRoots: new Set(),
            css: '',
            syncing: false,
            rafId: 0,
            onOver: null,
            onAction: null,
            onLeave: null,
        };
        function clearActive() {
            if (st.observer) st.observer.disconnect();
            if (st.activeEl && st.activeEl.removeAttribute) {
                st.activeEl.removeAttribute('data-c-m');
            }
            st.activeEl = null;
        }
        function ensureShadowStyle(el) {
            if (!el || !el.getRootNode) return;
            const root = el.getRootNode();
            if (root && root.nodeType === 11 && !st.shadowRoots.has(root)) {
                st.shadowRoots.add(root);
                let se = root.getElementById ? root.getElementById('grid-cursor-style') : null;
                if (!se) {
                    se = document.createElement('style');
                    se.id = 'grid-cursor-style';
                    root.appendChild(se);
                }
                if (st.css && se.textContent !== st.css) se.textContent = st.css;
            }
        }
        function syncCursor(el) {
            if (!el || el.nodeType !== 1 || st.syncing) return;
            st.syncing = true;
            try {
                const had = el.getAttribute('data-c-m');
                if (had !== null) el.removeAttribute('data-c-m');
                const cur = (getComputedStyle(el).cursor || '').trim().toLowerCase();
                if (cur === 'none' || cur.startsWith('url(')) {
                    // Preserve fullscreen video/game cursor:none and custom url(...) cursors.
                } else {
                    const mapped = CURSOR_KEYWORD_MAP[cur];
                    if (mapped) el.setAttribute('data-c-m', mapped);
                }
            } catch (_) {
            } finally {
                st.syncing = false;
            }
        }
        st.observer = typeof MutationObserver === 'function'
            ? new MutationObserver(() => {
                if (st.activeEl) syncCursor(st.activeEl);
            })
            : null;
        st.onOver = (e) => {
            let t = (e.composedPath && e.composedPath()[0]) || e.target;
            while (t && t.nodeType !== 1) t = t.parentNode;
            if (!t || t === document.documentElement) {
                clearActive();
                return;
            }
            if (t !== st.activeEl) {
                clearActive();
                st.activeEl = t;
                ensureShadowStyle(t);
                if (st.observer) {
                    st.observer.observe(t, {
                        attributes: true,
                        attributeFilter: ['style', 'class', 'disabled', 'aria-disabled'],
                        subtree: false,
                    });
                }
            }
            syncCursor(t);
        };
        st.onMove = (e) => {
            let t = (e.composedPath && e.composedPath()[0]) || e.target;
            while (t && t.nodeType !== 1) t = t.parentNode;
            if (t === st.activeEl) return;
            st.onOver(e);
        };
        st.onAction = () => {
            if (st.activeEl) syncCursor(st.activeEl);
            if (!st.rafId && window.requestAnimationFrame) {
                st.rafId = window.requestAnimationFrame(() => {
                    st.rafId = 0;
                    if (st.activeEl) syncCursor(st.activeEl);
                });
            }
        };
        st.onLeave = () => clearActive();
        document.addEventListener('pointerover', st.onOver, true);
        document.addEventListener('pointermove', st.onMove, { capture: true, passive: true });
        document.addEventListener('pointerdown', st.onAction, true);
        document.addEventListener('pointerup', st.onAction, true);
        document.addEventListener('dragstart', st.onAction, true);
        document.addEventListener('dragend', st.onAction, true);
        document.documentElement.addEventListener('pointerleave', st.onLeave, true);
        window.__gridCursorState = st;
    }

    function applyCursor(themeObj) {
        const cfg = resolveConfig(themeObj);
        const existing = document.getElementById('grid-cursor-style');
        if (cfg.cursorStyle === 'system') {
            if (existing) existing.remove();
            teardownCursorMapper();
            return cfg;
        }
        const svgs = buildCursorSvgs(cfg.cursorStyle, cfg.cursorPx, cfg.accent, cfg.accent2, cfg.bg, cfg.ink);
        const preloadKey = `${cfg.cursorStyle}|${cfg.cursorPx}|${cfg.accent}|${cfg.accent2}|${cfg.bg}|${cfg.ink}`;
        preloadCursors(svgs, preloadKey);
        const vars = CURSOR_VAR_MAP.map(([k, v, fb]) => {
            const c = svgs[k];
            return `--c-${v}: url("${c.u}") ${c.x} ${c.y}, ${fb};`;
        }).join(' ');
        const attrRules = CURSOR_VAR_MAP.map(([k, v]) => `:not(#__c0):not(#__c1)[data-c-m="${k}"] { cursor: var(--c-${v}) !important; }`).join('\n  ');
        const css = `@media (hover: hover) and (pointer: fine) {
  :root, :host { ${vars} }
  html, body { cursor: var(--c-d); }
  a[href], a.list-link, button:not(:disabled), [role="button"]:not([aria-disabled="true"]), select:not(:disabled), summary, label[for], label, input[type="button"], input[type="submit"], input[type="reset"], input[type="checkbox"], input[type="radio"], input[type="range"], input[type="color"], input[type="file"], .bm-chip, .bm-chip *, .bm-overflow-btn, .pm-item, .pm-item *, .dial-tile, .dial-tile *, .tab, .tab *, .nav-item, .icon-btn, .star-btn, .win-btn {
    cursor: var(--c-p);
  }
  .drag-handle, .brand-badge, .drag-spacer {
    cursor: var(--c-g);
  }
  button:disabled, input:disabled, select:disabled, textarea:disabled, [aria-disabled="true"] {
    cursor: var(--c-na);
  }
  input[type="text"], input[type="search"], input[type="url"], input[type="email"], input[type="password"], input[type="number"], input[type="tel"], input:not([type]), textarea, [contenteditable="true"], [contenteditable=""] {
    cursor: var(--c-t);
  }
  body.bg-dragging, body.bg-dragging * {
    cursor: var(--c-gb) !important;
  }
  ${attrRules}
}`;
        const styleEl = existing || document.createElement('style');
        styleEl.id = 'grid-cursor-style';
        if (styleEl.textContent !== css) styleEl.textContent = css;
        if (!styleEl.parentNode && (document.head || document.documentElement)) {
            (document.head || document.documentElement).appendChild(styleEl);
        }
        installCursorMapper();
        if (window.__gridCursorState) window.__gridCursorState.css = css;
        syncShadowCursorStyles(css);
        return cfg;
    }

    function pickTrailColor(mode, idx, now, accent, accent2, alpha) {
        if (mode === 'accent') return hexToRgba(accent, alpha);
        if (mode === 'accent2') return hexToRgba(accent2, alpha);
        if (mode === 'rainbow') {
            const hue = ((now * 0.14) + idx * 28) % 360;
            return `hsla(${hue.toFixed(1)}, 86%, 64%, ${alpha})`;
        }
        return hexToRgba(idx % 3 === 0 ? accent : accent2, alpha);
    }

    function createTrailEngine() {
        const nodes = [];
        const particles = [];
        const MAX_NODES = 24;
        const MAX_PARTICLES = 64;
        let emitSeq = 0;

        function clear() {
            nodes.length = 0;
            particles.length = 0;
        }

        function emit(x, y, vx = 0, vy = 0, opts = {}) {
            const style = opts.style || 'ribbon';
            if (style === 'off') {
                clear();
                return;
            }
            const intensity = Math.max(0.4, Math.min(1.6, opts.scale || 1.0));
            const isDrag = !!opts.dragging;
            const alphaBase = Math.min(1, (isDrag ? 0.96 : 0.68) * intensity);
            const cvx = Math.max(-28, Math.min(28, vx || 0));
            const cvy = Math.max(-28, Math.min(28, vy || 0));
            emitSeq += 1;

            nodes.push({ x, y, vx: cvx, vy: cvy, r: isDrag ? 44 : 28, alpha: alphaBase, seq: emitSeq, age: 0 });
            if (nodes.length > MAX_NODES) nodes.shift();

            const chars = opts.chars || '✦+*·◇○';
            if (style === 'sparks') {
                const count = Math.min(4, Math.max(1, Math.round((isDrag ? 2 : 1) * intensity)));
                for (let i = 0; i < count; i++) {
                    const ang = Math.atan2(cvy, cvx) + Math.PI + (Math.random() - 0.5) * 1.4;
                    const spd = (isDrag ? 2.4 : 1.3) + Math.random() * 2.2;
                    particles.push({
                        kind: 'spark', x, y,
                        vx: Math.cos(ang) * spd, vy: Math.sin(ang) * spd,
                        size: 2.2 + Math.random() * 2.5,
                        alpha: alphaBase, decay: 0.88 + Math.random() * 0.05,
                        seq: emitSeq + i,
                    });
                }
            } else if (style === 'glyphs') {
                if (isDrag || emitSeq % 2 === 0) {
                    particles.push({
                        kind: 'glyph', x: x + (Math.random() - 0.5) * 12, y: y + (Math.random() - 0.5) * 12,
                        vx: (Math.random() - 0.5) * 0.6, vy: -0.7 - Math.random() * 1.1,
                        ch: chars[emitSeq % chars.length] || '✦',
                        size: Math.round(13 + 4 * intensity),
                        alpha: Math.min(1, alphaBase * 0.95), decay: 0.93,
                        seq: emitSeq,
                    });
                }
            } else if (style === 'pixel') {
                const grid = 6;
                const count = isDrag ? 2 : 1;
                for (let i = 0; i < count; i++) {
                    const gx = Math.round((x + (Math.random() - 0.5) * 16) / grid) * grid;
                    const gy = Math.round((y + (Math.random() - 0.5) * 16) / grid) * grid;
                    particles.push({
                        kind: 'pixel', x: gx, y: gy,
                        vx: (Math.random() - 0.5) * 0.5, vy: -0.35,
                        size: Math.round((isDrag ? 7 : 5) * Math.min(1.3, intensity)),
                        alpha: alphaBase, decay: 0.91,
                        seq: emitSeq + i,
                    });
                }
            } else if (style === 'rings') {
                if (isDrag || emitSeq % 3 === 0) {
                    particles.push({
                        kind: 'ring', x, y,
                        r: 5, speed: (isDrag ? 2.4 : 1.7) * Math.min(1.3, intensity),
                        alpha: Math.min(0.9, alphaBase * 0.78), decay: 0.93,
                        seq: emitSeq,
                    });
                }
            } else if (style === 'stardust') {
                const count = Math.min(3, Math.max(1, Math.round((isDrag ? 2 : 1) * intensity)));
                for (let i = 0; i < count; i++) {
                    particles.push({
                        kind: 'star', x: x + (Math.random() - 0.5) * 14, y: y + (Math.random() - 0.5) * 14,
                        vx: (Math.random() - 0.5) * 0.9, vy: (Math.random() - 0.5) * 0.9 - 0.25,
                        size: (3 + Math.random() * 4.5) * Math.min(1.35, intensity),
                        alpha: alphaBase, decay: 0.92,
                        phase: Math.random() * 6.28,
                        seq: emitSeq + i,
                    });
                }
            }
            while (particles.length > MAX_PARTICLES) particles.shift();
        }

        function stepAndDraw(ctx, now, opts = {}) {
            const style = opts.style || 'ribbon';
            if (style === 'off') {
                clear();
                return { minY: Infinity, maxY: -Infinity, active: false, nodes };
            }
            const isLight = !!opts.isLight;
            const accent = opts.accent || '#df7d44';
            const accent2 = opts.accent2 || '#52b8ae';
            const colorMode = opts.colorMode || 'theme';
            const scale = Math.max(0.4, Math.min(1.6, opts.scale || 1.0));
            const glow = opts.glow || null;

            let minY = Infinity;
            let maxY = -Infinity;
            for (let i = nodes.length - 1; i >= 0; i--) {
                const pt = nodes[i];
                pt.r += 2.1;
                pt.alpha *= 0.89;
                pt.vx *= 0.88;
                pt.vy *= 0.88;
                pt.age += 1;
                if (pt.alpha < 0.04) {
                    nodes.splice(i, 1);
                } else {
                    const pad = pt.r + 64;
                    if (pt.y - pad < minY) minY = pt.y - pad;
                    if (pt.y + pad > maxY) maxY = pt.y + pad;
                }
            }
            for (let i = particles.length - 1; i >= 0; i--) {
                const p = particles[i];
                if (p.kind === 'ring') {
                    p.r += p.speed;
                } else {
                    p.x += p.vx || 0;
                    p.y += p.vy || 0;
                    p.vx = (p.vx || 0) * 0.94;
                    p.vy = (p.vy || 0) * 0.94;
                }
                p.alpha *= p.decay;
                if (p.alpha < 0.04) particles.splice(i, 1);
            }

            if (ctx) {
                ctx.save();
                if (style === 'ribbon') {
                    if (nodes.length >= 2) {
                        ctx.lineCap = 'round';
                        ctx.lineJoin = 'round';
                        for (let i = 1; i < nodes.length; i++) {
                            const a = nodes[i - 1];
                            const b = nodes[i];
                            const segA = Math.min(a.alpha, b.alpha);
                            if (segA < 0.04) continue;
                            ctx.strokeStyle = pickTrailColor(colorMode, b.seq, now, accent, accent2, segA * (isLight ? 0.16 : 0.24) * scale);
                            ctx.lineWidth = (4 + segA * 15) * Math.min(1.25, scale);
                            ctx.beginPath();
                            ctx.moveTo(a.x, a.y);
                            ctx.lineTo(b.x, b.y);
                            ctx.stroke();
                            ctx.strokeStyle = pickTrailColor(colorMode, b.seq + 1, now, accent, accent2, segA * (isLight ? 0.26 : 0.36) * scale);
                            ctx.lineWidth = (1.4 + segA * 3) * Math.min(1.25, scale);
                            ctx.beginPath();
                            ctx.moveTo(a.x, a.y);
                            ctx.lineTo(b.x, b.y);
                            ctx.stroke();
                        }
                    }
                    if (glow && nodes.length > 0) {
                        for (let i = 0; i < nodes.length; i += 2) {
                            const pt = nodes[i];
                            const gSize = (135 + pt.r * 1.0) * Math.min(1.2, scale);
                            ctx.globalAlpha = pt.alpha * (isLight ? 0.30 : 0.42);
                            ctx.drawImage(glow, pt.x - gSize / 2, pt.y - gSize / 2, gSize, gSize);
                        }
                        ctx.globalAlpha = 1;
                    }
                } else if (style === 'constellation') {
                    const maxD = 128 * Math.min(1.2, scale);
                    const maxD2 = maxD * maxD;
                    ctx.lineWidth = 1.1;
                    for (let i = 0; i < nodes.length; i++) {
                        const a = nodes[i];
                        for (let j = i + 1; j < nodes.length && j <= i + 6; j++) {
                            const b = nodes[j];
                            const dx = a.x - b.x;
                            const dy = a.y - b.y;
                            const d2 = dx * dx + dy * dy;
                            if (d2 < maxD2) {
                                const f = (1 - Math.sqrt(d2) / maxD) * Math.min(a.alpha, b.alpha);
                                ctx.strokeStyle = pickTrailColor(colorMode, a.seq + j, now, accent, accent2, f * (isLight ? 0.46 : 0.60));
                                ctx.beginPath();
                                ctx.moveTo(a.x, a.y);
                                ctx.lineTo(b.x, b.y);
                                ctx.stroke();
                            }
                        }
                        ctx.fillStyle = pickTrailColor(colorMode, a.seq, now, accent, accent2, a.alpha * (isLight ? 0.72 : 0.90));
                        ctx.beginPath();
                        ctx.arc(a.x, a.y, 1.8 + a.alpha * 2.2 * Math.min(1.25, scale), 0, Math.PI * 2);
                        ctx.fill();
                    }
                } else if (style === 'stardust' && nodes.length >= 2) {
                    ctx.lineCap = 'round';
                    for (let i = 1; i < nodes.length; i++) {
                        const a = nodes[i - 1];
                        const b = nodes[i];
                        const segA = Math.min(a.alpha, b.alpha);
                        ctx.strokeStyle = pickTrailColor(colorMode, b.seq, now, accent, accent2, segA * 0.22 * scale);
                        ctx.lineWidth = 2 + segA * 4;
                        ctx.beginPath();
                        ctx.moveTo(a.x, a.y);
                        ctx.lineTo(b.x, b.y);
                        ctx.stroke();
                    }
                }

                for (let i = 0; i < particles.length; i++) {
                    const p = particles[i];
                    const col = pickTrailColor(colorMode, p.seq, now, accent, accent2, p.alpha * (isLight ? 0.78 : 0.92));
                    if (p.kind === 'spark') {
                        ctx.strokeStyle = col;
                        ctx.lineWidth = p.size * 0.7;
                        ctx.lineCap = 'round';
                        ctx.beginPath();
                        ctx.moveTo(p.x, p.y);
                        ctx.lineTo(p.x - (p.vx || 0) * 3.5, p.y - (p.vy || 0) * 3.5);
                        ctx.stroke();
                    } else if (p.kind === 'glyph') {
                        ctx.font = `700 ${p.size}px "Cascadia Mono", Consolas, monospace`;
                        ctx.textAlign = 'center';
                        ctx.textBaseline = 'middle';
                        ctx.fillStyle = col;
                        ctx.fillText(p.ch, p.x, p.y);
                    } else if (p.kind === 'pixel') {
                        ctx.fillStyle = col;
                        ctx.fillRect(p.x - p.size / 2, p.y - p.size / 2, p.size, p.size);
                    } else if (p.kind === 'ring') {
                        ctx.strokeStyle = col;
                        ctx.lineWidth = 1.6;
                        ctx.beginPath();
                        ctx.arc(p.x, p.y, p.r, 0, Math.PI * 2);
                        ctx.stroke();
                    } else if (p.kind === 'star') {
                        const twinkle = 0.65 + 0.35 * Math.sin(now * 0.015 + p.phase);
                        const r = p.size * twinkle;
                        ctx.fillStyle = col;
                        ctx.beginPath();
                        ctx.moveTo(p.x, p.y - r);
                        ctx.lineTo(p.x + r * 0.28, p.y - r * 0.28);
                        ctx.lineTo(p.x + r, p.y);
                        ctx.lineTo(p.x + r * 0.28, p.y + r * 0.28);
                        ctx.lineTo(p.x, p.y + r);
                        ctx.lineTo(p.x - r * 0.28, p.y + r * 0.28);
                        ctx.lineTo(p.x - r, p.y);
                        ctx.lineTo(p.x - r * 0.28, p.y - r * 0.28);
                        ctx.closePath();
                        ctx.fill();
                    }
                }
                ctx.restore();
            }

            return {
                minY,
                maxY,
                active: nodes.length > 0 || particles.length > 0,
                nodes,
            };
        }

        return { emit, stepAndDraw, clear, nodes };
    }

    window.__gridFx = {
        THEMES,
        THEME_ALIASES,
        CURSOR_STYLES,
        TRAIL_STYLES,
        TRAIL_TRIGGERS,
        TRAIL_COLORS,
        canonicalTheme,
        validHex,
        hexToRgba,
        resolveConfig,
        applyThemePalette,
        buildCursorSvgs,
        applyCursor,
        createTrailEngine,
    };
})();
