import { useId, type ReactNode } from "react";

export function Logo({ className = "h-10 w-10", title = "MiniRunner" }: { className?: string; title?: string }) {
  const id = useId().replace(/:/g, "");
  const blue = `${id}-blue`;
  const shell = `${id}-shell`;
  const visor = `${id}-visor`;
  return (
    <svg viewBox="0 0 512 512" className={`${className} shrink-0`} role="img" aria-label={title}>
      <defs>
        <linearGradient id={blue} x1=".3" y1="0" x2=".58" y2="1">
          <stop stopColor="#31B7FF" />
          <stop offset=".47" stopColor="#0A84FF" />
          <stop offset="1" stopColor="#0342CA" />
        </linearGradient>
        <linearGradient id={shell} x1="0" y1="0" x2="0" y2="1">
          <stop stopColor="#FFFFFF" />
          <stop offset=".65" stopColor="#F7FCFF" />
          <stop offset="1" stopColor="#C5EBFF" />
        </linearGradient>
        <linearGradient id={visor} x1=".4" y1="0" x2=".62" y2="1">
          <stop stopColor="#042767" />
          <stop offset="1" stopColor="#0859CD" />
        </linearGradient>
      </defs>
      <path fill={`url(#${blue})`} d="M157 0H355C412 0 438 5 463 23C495 46 512 75 512 157V355C512 412 507 438 489 463C466 495 437 512 355 512H157C100 512 74 507 49 489C17 466 0 437 0 355V157C0 100 5 74 23 49C46 17 75 0 157 0Z" />
      <g fill="#A8F4FF">
        <path d="M83 166C130 166 107 250 158 250H208M63 250H160M83 334C130 334 107 250 158 250" fill="none" stroke="#A8F4FF" strokeWidth="24" />
        <circle cx="83" cy="166" r="26" />
        <circle cx="62" cy="250" r="26" />
        <circle cx="83" cy="334" r="26" />
      </g>
      <g transform="matrix(1 0 -.135 1 34 5)">
        <path d="M289 155L268 97" fill="none" stroke="#fff" strokeWidth="24" />
        <circle cx="265" cy="91" r="30" fill="#fff" />
        <rect x="182" y="147" width="274" height="196" rx="76" fill={`url(#${shell})`} />
        <rect x="219" y="184" width="207" height="122" rx="55" fill={`url(#${visor})`} />
        <g fill="#ADF9FF">
          <rect x="268" y="212" width="36" height="66" rx="18" />
          <rect x="348" y="212" width="36" height="66" rx="18" />
        </g>
        <path fill={`url(#${shell})`} fillRule="evenodd" d="M221 362H374a39 39 0 0 1 0 78H221a39 39 0 0 1 0-78ZM221 384a17 17 0 1 0 0 34a17 17 0 1 0 0-34ZM374 384a17 17 0 1 0 0 34a17 17 0 1 0 0-34Z" />
      </g>
    </svg>
  );
}

export function Card({
  title,
  action,
  children,
  testId,
}: {
  title: string;
  action?: ReactNode;
  children: ReactNode;
  testId?: string;
}) {
  return (
    <section
      data-testid={testId}
      className="rounded-2xl border border-black/5 bg-white p-4 shadow-card dark:border-white/10 dark:bg-zinc-900"
    >
      <div className="mb-3 flex items-center justify-between gap-3">
        <h2 className="text-sm font-semibold tracking-tight text-zinc-900 dark:text-zinc-100">{title}</h2>
        {action}
      </div>
      {children}
    </section>
  );
}

export function Gauge({
  label,
  value,
  display,
  tone,
}: {
  label: string;
  value: number;
  display: string;
  tone: "blue" | "green" | "orange" | "red";
}) {
  const pct = Math.max(0, Math.min(100, value));
  const radius = 42;
  const circumference = 2 * Math.PI * radius;
  const dash = (pct / 100) * circumference;
  const color = {
    blue: "#0A84FF",
    green: "#30D158",
    orange: "#FF9F0A",
    red: "#FF453A",
  }[tone];
  return (
    <div className="flex items-center gap-3">
      <svg viewBox="0 0 108 108" className="h-24 w-24 shrink-0">
        <circle cx="54" cy="54" r={radius} fill="none" stroke="currentColor" strokeWidth="8" className="text-zinc-200 dark:text-zinc-800" />
        <circle
          cx="54"
          cy="54"
          r={radius}
          fill="none"
          stroke={color}
          strokeWidth="8"
          strokeLinecap="round"
          strokeDasharray={`${dash} ${circumference - dash}`}
          transform="rotate(-90 54 54)"
        />
        <text x="54" y="58" textAnchor="middle" className="fill-zinc-900 text-[13px] font-semibold dark:fill-zinc-100">
          {Math.round(pct)}%
        </text>
      </svg>
      <div>
        <p className="text-xs font-medium uppercase tracking-wide text-zinc-500">{label}</p>
        <p className="mt-1 text-lg font-semibold tabular-nums">{display}</p>
      </div>
    </div>
  );
}

export function Sparkline({
  values,
  stroke,
  label,
}: {
  values: number[];
  stroke: string;
  label: string;
}) {
  const width = 320;
  const height = 56;
  const min = Math.min(...values, 0);
  const max = Math.max(...values, 1);
  const span = max - min || 1;
  const path = values
    .map((value, index) => {
      const x = values.length === 1 ? 0 : (index / (values.length - 1)) * width;
      const y = height - ((value - min) / span) * (height - 8) - 4;
      return `${index === 0 ? "M" : "L"}${x.toFixed(1)},${y.toFixed(1)}`;
    })
    .join(" ");
  return (
    <div>
      <div className="mb-1 flex items-center justify-between text-xs text-zinc-500">
        <span>{label}</span>
        <span className="tabular-nums">{values.length ? values[values.length - 1].toFixed(0) : "—"}</span>
      </div>
      <svg viewBox={`0 0 ${width} ${height}`} className="h-14 w-full">
        <path d={path} fill="none" stroke={stroke} strokeWidth="2.5" strokeLinejoin="round" strokeLinecap="round" />
      </svg>
    </div>
  );
}

export function Button({
  children,
  onClick,
  tone = "secondary",
  testId,
  disabled,
  type = "button",
}: {
  children: ReactNode;
  onClick?: () => void;
  tone?: "primary" | "secondary" | "danger";
  testId?: string;
  disabled?: boolean;
  type?: "button" | "submit";
}) {
  const tones = {
    primary: "bg-[#0A84FF] text-white hover:bg-[#0070e0]",
    secondary:
      "bg-zinc-100 text-zinc-900 hover:bg-zinc-200 dark:bg-zinc-800 dark:text-zinc-100 dark:hover:bg-zinc-700",
    danger: "bg-[#FF453A] text-white hover:bg-[#e0362c]",
  };
  return (
    <button
      type={type}
      data-testid={testId}
      disabled={disabled}
      onClick={onClick}
      className={`rounded-xl px-3 py-2 text-sm font-medium transition disabled:cursor-not-allowed disabled:opacity-50 ${tones[tone]}`}
    >
      {children}
    </button>
  );
}

export function Field({
  label,
  children,
}: {
  label: string;
  children: ReactNode;
}) {
  return (
    <label className="block text-sm">
      <span className="mb-1 block text-xs font-medium text-zinc-500">{label}</span>
      {children}
    </label>
  );
}

export const inputClass =
  "w-full rounded-xl border border-black/10 bg-white px-3 py-2 text-sm outline-none ring-[#0A84FF] focus:ring-2 dark:border-white/10 dark:bg-zinc-950";

export function Segmented<T extends string>({
  value,
  options,
  onChange,
  testId,
}: {
  value: T;
  options: { id: T; label: string }[];
  onChange: (value: T) => void;
  testId?: string;
}) {
  return (
    <div data-testid={testId} className="flex rounded-xl bg-zinc-100 p-1 dark:bg-zinc-800">
      {options.map((option) => (
        <button
          key={option.id}
          type="button"
          onClick={() => onChange(option.id)}
          className={`flex-1 rounded-lg px-2 py-1.5 text-xs font-medium ${
            value === option.id
              ? "bg-white text-zinc-900 shadow-sm dark:bg-zinc-950 dark:text-zinc-100"
              : "text-zinc-500"
          }`}
        >
          {option.label}
        </button>
      ))}
    </div>
  );
}
