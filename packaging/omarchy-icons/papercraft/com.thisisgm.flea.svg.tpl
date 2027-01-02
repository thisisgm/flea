<svg xmlns="http://www.w3.org/2000/svg" width="512" height="512" viewBox="0 0 72 72">
  <title>Flea</title>
  <desc>Flea's nine-band spiral in the theme's main color, with a hard shadow.</desc>
  <defs>
    <linearGradient id="main" x1="0" y1="0" x2="1" y2="1">
      <stop stop-color="{{ icon_main }}"/>
      <stop offset="1" stop-color="{{ icon_main_end }}"/>
    </linearGradient>
  </defs>
  <!-- 54x54 spiral on 72x72 (27x27 on 36x36): exact 6 px bands at 2x and 3 px at 1x on integer pixel edges, with a 2 px / 1 px hard shadow. -->
  <path d="M21 21H3V3H21V17H7V7H17V13H11V11H15V9H9V15H19V5H5V19H21Z" fill="{{ icon_shadow }}" transform="translate(1 1) scale(3)"/>
  <path d="M21 21H3V3H21V17H7V7H17V13H11V11H15V9H9V15H19V5H5V19H21Z" fill="url(#main)" transform="translate(1 -1) scale(3)"/>
</svg>
