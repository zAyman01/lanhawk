import type { CSSProperties } from "react";

export type StepId = "welcome" | "network" | "router" | "wifi" | "data" | "notify";
export type VisualTone = "neutral" | "good" | "warn";

const delay = (ms: number): CSSProperties => ({ ["--ob-delay" as string]: `${ms}ms` });

/**
 * Shared modular SVG schematic for all 6 onboarding steps.
 * Every element is authored in its completed resting state and bound to CSS
 * design tokens; finite entrance keyframes attach only when motion is allowed
 * so low-effects and reduced-motion always show the crisp resting diagram at
 * 0% idle CPU.
 */
export function OnboardingVisual({ step, tone = "neutral" }: { step: StepId; tone?: VisualTone }) {
  const accent =
    tone === "good" ? "var(--good)" : tone === "warn" ? "var(--warn)" : "var(--accent)";

  return (
    <div className="mb-5 flex items-center justify-center rounded-card border border-line bg-surface-2/60 px-6 py-4">
      <svg
        key={step}
        viewBox="0 0 360 132"
        className="h-28 w-full max-w-md"
        aria-hidden
      >
        {/* Subtle structural grid baseline */}
        <line x1="24" y1="112" x2="336" y2="112" stroke="var(--border)" strokeWidth="1" />

        {step === "welcome" && (
          <>
            <rect
              x="64"
              y="22"
              width="232"
              height="82"
              rx="12"
              fill="var(--surface)"
              stroke="var(--edge)"
              strokeWidth="1.25"
              className="ob-pop"
            />
            <line x1="64" y1="38" x2="296" y2="38" stroke="var(--border)" strokeWidth="1" />
            <circle cx="78" cy="30" r="3" fill="var(--edge)" />
            <circle cx="88" cy="30" r="3" fill="var(--edge)" />
            <circle cx="98" cy="30" r="3" fill={accent} className="ob-pop" style={delay(90)} />
            {/* Mini dashboard preview inside frame */}
            <circle
              cx="118"
              cy="72"
              r="20"
              fill="none"
              stroke="var(--border)"
              strokeWidth="5"
            />
            <path
              d="M 118 52 A 20 20 0 1 1 99 77"
              fill="none"
              stroke={accent}
              strokeWidth="5"
              strokeLinecap="round"
              pathLength="1"
              className="ob-draw"
              style={delay(80)}
            />
            <rect x="156" y="54" width="116" height="10" rx="5" fill="var(--surface-2)" stroke="var(--border)" />
            <rect x="156" y="54" width="84" height="10" rx="5" fill={accent} opacity="0.85" className="ob-fade" style={delay(120)} />
            <rect x="156" y="72" width="116" height="10" rx="5" fill="var(--surface-2)" stroke="var(--border)" />
            <rect x="156" y="72" width="58" height="10" rx="5" fill="var(--edge)" opacity="0.55" className="ob-fade" style={delay(180)} />
            <rect x="156" y="89" width="76" height="6" rx="3" fill="var(--border)" className="ob-fade" style={delay(220)} />
          </>
        )}

        {step === "network" && (
          <>
            {/* Hub to LAN node links */}
            {[
              [84, 34],
              [84, 88],
              [276, 34],
              [276, 88],
              [180, 18],
            ].map(([x, y], i) => (
              <line
                key={`${x}-${y}`}
                x1="180"
                y1="66"
                x2={x}
                y2={y}
                stroke={i % 2 === 0 ? accent : "var(--edge)"}
                strokeWidth="1.5"
                strokeOpacity={i % 2 === 0 ? 0.85 : 0.6}
                pathLength="1"
                className="ob-draw"
                style={delay(i * 55)}
              />
            ))}
            <circle cx="180" cy="66" r="24" fill="none" stroke={accent} strokeOpacity="0.28" strokeWidth="1.5" className="ob-pop" />
            <circle cx="180" cy="66" r="14" fill="var(--surface)" stroke={accent} strokeWidth="2" className="ob-pop" />
            <circle cx="180" cy="66" r="4" fill={accent} />
            {[
              [84, 34],
              [84, 88],
              [276, 34],
              [276, 88],
              [180, 18],
            ].map(([x, y], i) => (
              <circle
                key={`n-${x}-${y}`}
                cx={x}
                cy={y}
                r="9"
                fill="var(--surface)"
                stroke="var(--edge)"
                strokeWidth="1.5"
                className="ob-pop"
                style={delay(90 + i * 45)}
              />
            ))}
          </>
        )}

        {step === "router" && (
          <>
            <line x1="112" y1="64" x2="210" y2="64" stroke="var(--border)" strokeWidth="2" />
            <line x1="112" y1="64" x2="210" y2="64" stroke={accent} strokeWidth="2" pathLength="1" className="ob-draw" style={delay(90)} />
            {/* PC node */}
            <rect x="44" y="42" width="68" height="44" rx="8" fill="var(--surface)" stroke="var(--edge)" strokeWidth="1.5" className="ob-pop" />
            <line x1="60" y1="94" x2="96" y2="94" stroke="var(--edge)" strokeWidth="2" strokeLinecap="round" />
            <rect x="58" y="56" width="40" height="4" rx="2" fill="var(--border)" />
            <rect x="58" y="66" width="26" height="4" rx="2" fill={accent} />
            {/* Router box */}
            <rect x="210" y="46" width="104" height="38" rx="8" fill="var(--surface)" stroke={accent} strokeWidth="1.75" className="ob-pop" style={delay(60)} />
            <line x1="232" y1="46" x2="226" y2="22" stroke="var(--edge)" strokeWidth="2.5" strokeLinecap="round" className="ob-draw" style={delay(120)} />
            <line x1="292" y1="46" x2="298" y2="22" stroke="var(--edge)" strokeWidth="2.5" strokeLinecap="round" className="ob-draw" style={delay(160)} />
            <circle cx="234" cy="65" r="3.5" fill={accent} />
            <circle cx="248" cy="65" r="3.5" fill="var(--good)" />
            <circle cx="262" cy="65" r="3.5" fill="var(--border)" />
            <rect x="276" y="62" width="22" height="6" rx="3" fill="var(--surface-2)" stroke="var(--border)" />
            {/* Encrypted lock marker */}
            <circle cx="161" cy="64" r="11" fill="var(--surface)" stroke={accent} strokeWidth="1.5" className="ob-pop" style={delay(180)} />
            <path d="M157 64v-2a4 4 0 0 1 8 0v2m-9 0h10v6h-10z" fill="none" stroke={accent} strokeWidth="1.4" strokeLinecap="round" strokeLinejoin="round" />
          </>
        )}

        {step === "wifi" && (
          <>
            <path
              d="M 108 58 A 92 92 0 0 1 252 58"
              fill="none"
              stroke="var(--border)"
              strokeWidth="4"
              strokeLinecap="round"
              pathLength="1"
              className="ob-draw"
              style={delay(160)}
            />
            <path
              d="M 128 73 A 66 66 0 0 1 232 73"
              fill="none"
              stroke={accent}
              strokeOpacity="0.65"
              strokeWidth="4"
              strokeLinecap="round"
              pathLength="1"
              className="ob-draw"
              style={delay(100)}
            />
            <path
              d="M 150 88 A 38 38 0 0 1 210 88"
              fill="none"
              stroke={accent}
              strokeWidth="4"
              strokeLinecap="round"
              pathLength="1"
              className="ob-draw"
              style={delay(40)}
            />
            <circle cx="180" cy="96" r="7" fill={accent} className="ob-pop" />
          </>
        )}

        {step === "data" && (
          <>
            {/* Meter bars */}
            {[34, 54, 46, 72, 60, 84, 52].map((h, i) => (
              <rect
                key={i}
                x={62 + i * 24}
                y={104 - h}
                width="14"
                height={h}
                rx="4"
                fill={i === 5 ? accent : "var(--surface)"}
                stroke={i === 5 ? accent : "var(--edge)"}
                strokeWidth="1.25"
                className="ob-fade"
                style={delay(i * 45)}
              />
            ))}
            {/* Speed arc */}
            <path d="M 248 92 A 34 34 0 0 1 316 92" fill="none" stroke="var(--border)" strokeWidth="6" strokeLinecap="round" />
            <path
              d="M 248 92 A 34 34 0 0 1 304 66"
              fill="none"
              stroke={accent}
              strokeWidth="6"
              strokeLinecap="round"
              pathLength="1"
              className="ob-draw"
              style={delay(140)}
            />
            <line x1="282" y1="92" x2="298" y2="70" stroke="var(--fg)" strokeWidth="2.5" strokeLinecap="round" className="ob-pop" style={delay(200)} />
            <circle cx="282" cy="92" r="4" fill="var(--fg)" />
          </>
        )}

        {step === "notify" && (
          <>
            <path
              d="M 180 20 L 222 36 V 66 C 222 88 204 102 180 110 C 156 102 138 88 138 66 V 36 Z"
              fill="var(--surface)"
              stroke={accent}
              strokeWidth="2"
              strokeLinejoin="round"
              className="ob-pop"
            />
            <path
              d="M 164 64 L 175 75 L 198 52"
              fill="none"
              stroke={accent}
              strokeWidth="3.5"
              strokeLinecap="round"
              strokeLinejoin="round"
              pathLength="1"
              className="ob-draw"
              style={delay(120)}
            />
            <rect x="74" y="46" width="44" height="22" rx="6" fill="var(--surface)" stroke="var(--border)" className="ob-fade" style={delay(150)} />
            <circle cx="88" cy="57" r="4" fill={accent} />
            <line x1="97" y1="57" x2="109" y2="57" stroke="var(--edge)" strokeWidth="2" strokeLinecap="round" />
            <rect x="242" y="54" width="44" height="22" rx="6" fill="var(--surface)" stroke="var(--border)" className="ob-fade" style={delay(210)} />
            <circle cx="256" cy="65" r="4" fill="var(--good)" />
            <line x1="265" y1="65" x2="277" y2="65" stroke="var(--edge)" strokeWidth="2" strokeLinecap="round" />
          </>
        )}
      </svg>
    </div>
  );
}
