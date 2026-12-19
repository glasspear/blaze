export function BlazeLogo({ size = 30 }: { size?: number }) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 1024 1024"
      xmlns="http://www.w3.org/2000/svg"
      style={{ display: "block", flexShrink: 0 }}
      aria-label="Blaze"
    >
      <defs>
        <linearGradient id="blaze-logo-bg" x1="0%" y1="0%" x2="100%" y2="100%">
          <stop offset="0%" stopColor="var(--accent-grad-top)" />
          <stop offset="100%" stopColor="var(--accent-grad-bot)" />
        </linearGradient>
      </defs>
      <rect x="64" y="64" width="896" height="896" rx="224" fill="url(#blaze-logo-bg)" />
      <g transform="translate(152,152) scale(30)">
        <path
          d="M12.2 2.4C12.2 2.4 17.5 6.8 17.5 12.1C17.5 15.8 15.1 19.3 12 21.1C8.9 19.3 6.5 15.8 6.5 12.1C6.5 9.6 7.8 7.5 9.3 6.1C9.1 8.1 9.9 9.7 11.1 10.6C10.9 7.6 12.2 2.4 12.2 2.4Z"
          fill="#FFFFFF"
          fillOpacity="0.96"
        />
        <path
          d="M12 13.2L13.7 15.9C13.9 16.3 13.6 16.8 13.2 16.8H10.8C10.4 16.8 10.1 16.3 10.3 15.9L12 13.2Z"
          fill="var(--accent-grad-bot)"
        />
      </g>
    </svg>
  );
}
