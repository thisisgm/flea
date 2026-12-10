<svg xmlns="http://www.w3.org/2000/svg" width="512" height="512" viewBox="0 0 512 512">
  <title>Flea</title>
  <desc>Flea's spiral mark in a dark rounded tile in the theme's colors, with hard shadows.</desc>
  <defs>
    <linearGradient id="main" x1="0" y1="0" x2="1" y2="1">
      <stop stop-color="{{ icon_main }}"/>
      <stop offset="1" stop-color="{{ icon_main_end }}"/>
    </linearGradient>
  </defs>
  <g transform="translate(256 256) scale(1.2) translate(-256 -256)">
    <!-- The tile; one hard shadow, as Hype's slides. -->
    <rect x="84" y="84" width="344" height="344" rx="26" fill="{{ icon_shadow }}" transform="translate(0 8)"/>
    <rect x="84" y="84" width="344" height="344" rx="26" fill="{{ icon_body }}" stroke="{{ icon_edge }}" stroke-width="3"/>
    <!-- Flea's spiral mark on the 24-unit grid, raised off the tile. -->
    <g transform="translate(256 256) scale(12) translate(-12 -12)">
      <path d="M21 21H3V3h18v14H7V7h10v6h-6" fill="none" stroke="{{ icon_shadow }}" stroke-width="2" stroke-linecap="square" stroke-linejoin="miter" transform="translate(0 0.7)"/>
      <path d="M21 21H3V3h18v14H7V7h10v6h-6" fill="none" stroke="url(#main)" stroke-width="2" stroke-linecap="square" stroke-linejoin="miter"/>
    </g>
  </g>
</svg>
