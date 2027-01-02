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

    function buildCursorSvgs(style, size, accent, accent2, bg, ink) {
        const s = Math.max(18, Math.min(32, size || 26));
        const a = accent || '#df7d44';
        const b = accent2 || '#52b8ae';
        const fillBg = bg || '#0c0d10';
        const k = ink || '#e8e2d4';
        const scale = s / 26;
        const h = (n) => Math.max(0, Math.min(s - 1, Math.round(n * scale)));

        if (style === 'reticle') {
            return {
                def: svgUri(`<svg xmlns="http://www.w3.org/2000/svg" width="${s}" height="${s}" viewBox="0 0 26 26"><circle cx="13" cy="13" r="7" fill="none" stroke="${a}" stroke-width="1.8"/><line x1="13" y1="2" x2="13" y2="8" stroke="${b}" stroke-width="1.8"/><line x1="13" y1="18" x2="13" y2="24" stroke="${b}" stroke-width="1.8"/><line x1="2" y1="13" x2="8" y2="13" stroke="${b}" stroke-width="1.8"/><line x1="18" y1="13" x2="24" y2="13" stroke="${b}" stroke-width="1.8"/><circle cx="13" cy="13" r="2" fill="${k}"/></svg>`),
                ptr: svgUri(`<svg xmlns="http://www.w3.org/2000/svg" width="${s}" height="${s}" viewBox="0 0 26 26"><circle cx="13" cy="13" r="8" fill="${a}" fill-opacity="0.22" stroke="${b}" stroke-width="2"/><polygon points="13,5 15.5,10.5 21,13 15.5,15.5 13,21 10.5,15.5 5,13 10.5,10.5" fill="none" stroke="${a}" stroke-width="1.4"/><circle cx="13" cy="13" r="2.2" fill="${k}"/></svg>`),
                dx: h(13), dy: h(13), px: h(13), py: h(13),
            };
        }
        if (style === 'pixel') {
            return {
                def: svgUri(`<svg xmlns="http://www.w3.org/2000/svg" width="${s}" height="${s}" viewBox="0 0 26 26" shape-rendering="crispEdges"><path d="M3 2h4v3h3v3h3v3h3v3h3v4h-6v4h-3v-4H7v3H3z" fill="${fillBg}"/><path d="M4 3h2v3h3v3h3v3h3v3h3v2h-6v4h-1v-4H6v3H4z" fill="${b}"/><rect x="4" y="3" width="2" height="2" fill="${a}"/></svg>`),
                ptr: svgUri(`<svg xmlns="http://www.w3.org/2000/svg" width="${s}" height="${s}" viewBox="0 0 26 26" shape-rendering="crispEdges"><path d="M4 2h5v4h4v4h4v4h4v4h-6v4h-4v-4H8v3H4z" fill="${fillBg}"/><path d="M5 3h3v4h4v4h4v4h4v2h-6v4h-2v-4H7v3H5z" fill="${a}"/><rect x="5" y="3" width="3" height="3" fill="${b}"/></svg>`),
                dx: h(4), dy: h(3), px: h(5), py: h(3),
            };
        }
        if (style === 'neon') {
            return {
                def: svgUri(`<svg xmlns="http://www.w3.org/2000/svg" width="${s}" height="${s}" viewBox="0 0 26 26"><path d="M4 3L20 12L12.5 14L10 21.5Z" fill="${fillBg}" stroke="${b}" stroke-width="2" stroke-linejoin="round"/><path d="M6.2 5.7L17.2 11.9L11.6 13.4L9.9 18.6Z" fill="${a}" fill-opacity="0.88"/></svg>`),
                ptr: svgUri(`<svg xmlns="http://www.w3.org/2000/svg" width="${s}" height="${s}" viewBox="0 0 26 26"><path d="M4 3L20 12L12.5 14L10 21.5Z" fill="${b}" stroke="${k}" stroke-width="1.6" stroke-linejoin="round"/><circle cx="19" cy="19" r="3.6" fill="${a}" stroke="${fillBg}" stroke-width="1.4"/></svg>`),
                dx: h(4), dy: h(3), px: h(4), py: h(3),
            };
        }
        if (style === 'dot') {
            return {
                def: svgUri(`<svg xmlns="http://www.w3.org/2000/svg" width="${s}" height="${s}" viewBox="0 0 26 26"><circle cx="13" cy="13" r="6.5" fill="none" stroke="${a}" stroke-width="1.8"/><circle cx="13" cy="13" r="2.8" fill="${b}"/></svg>`),
                ptr: svgUri(`<svg xmlns="http://www.w3.org/2000/svg" width="${s}" height="${s}" viewBox="0 0 26 26"><circle cx="13" cy="13" r="8.5" fill="${b}" fill-opacity="0.22" stroke="${b}" stroke-width="2"/><circle cx="13" cy="13" r="3.4" fill="${a}"/></svg>`),
                dx: h(13), dy: h(13), px: h(13), py: h(13),
            };
        }
        // cassette (default Grid tactical arrow)
        return {
            def: svgUri(`<svg xmlns="http://www.w3.org/2000/svg" width="${s}" height="${s}" viewBox="0 0 26 26"><path d="M3 3L19.5 10.5L12.2 13L9.8 20.5Z" fill="${fillBg}" stroke="${k}" stroke-width="1.6" stroke-linejoin="round"/><path d="M5.4 5.4L16.3 10.4L11 12.2L9.3 17.4Z" fill="${a}"/><rect x="14.5" y="15.5" width="4" height="4" rx="0.8" fill="${b}" stroke="${fillBg}" stroke-width="1"/></svg>`),
            ptr: svgUri(`<svg xmlns="http://www.w3.org/2000/svg" width="${s}" height="${s}" viewBox="0 0 26 26"><path d="M3 3L19.5 10.5L12.2 13L9.8 20.5Z" fill="${b}" stroke="${fillBg}" stroke-width="1.8" stroke-linejoin="round"/><path d="M5.4 5.4L16.3 10.4L11 12.2L9.3 17.4Z" fill="${a}"/><circle cx="19" cy="19" r="3" fill="${k}" stroke="${fillBg}" stroke-width="1.2"/></svg>`),
            dx: h(3), dy: h(3), px: h(3), py: h(3),
        };
    }

    function applyCursor(themeObj) {
        const cfg = resolveConfig(themeObj);
        const existing = document.getElementById('grid-cursor-style');
        if (cfg.cursorStyle === 'system') {
            if (existing) existing.remove();
            return cfg;
        }
        const svgs = buildCursorSvgs(cfg.cursorStyle, cfg.cursorPx, cfg.accent, cfg.accent2, cfg.bg, cfg.ink);
        const css = `@media (hover: hover) and (pointer: fine) {
  html, body { cursor: url("${svgs.def}") ${svgs.dx} ${svgs.dy}, auto; }
  a, button, [role="button"], select, summary, label, .tab, .bm-chip, .dial-tile, .ag-starter, .ag-src-chip, .ag-muse-chip, .pm-item, .pm-theme-chip, .mode-opt, .fx-chip, .ts-chip, .scope-chip, .v-tab, .nav-pill, .btn-tac, .toggle-pill, .ag-mini-btn, .hl-card, .arcade-card {
    cursor: url("${svgs.ptr}") ${svgs.px} ${svgs.py}, pointer;
  }
  input[type="text"], input[type="search"], input[type="password"], input:not([type]), textarea, [contenteditable="true"] {
    cursor: text;
  }
  body.bg-dragging, body.bg-dragging * {
    cursor: grabbing;
  }
}`;
        const styleEl = existing || document.createElement('style');
        styleEl.id = 'grid-cursor-style';
        styleEl.textContent = css;
        if (!existing && document.head) document.head.appendChild(styleEl);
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
        applyCursor,
        createTrailEngine,
    };
})();
