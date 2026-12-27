export default function BrandMark({ size = 34 }: { size?: number }) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 64 64"
      aria-hidden="true"
      className="brand-mark"
    >
      <rect width="64" height="64" rx="15" fill="#0a0d11" />
      <rect
        x="1"
        y="1"
        width="62"
        height="62"
        rx="14"
        fill="none"
        stroke="#c8ff4d"
        strokeOpacity=".28"
      />
      <path
        d="M21 15v34h18"
        fill="none"
        stroke="#c8ff4d"
        strokeWidth="6"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
      <circle cx="44" cy="21" r="4.5" fill="#ff7a45" />
    </svg>
  );
}
