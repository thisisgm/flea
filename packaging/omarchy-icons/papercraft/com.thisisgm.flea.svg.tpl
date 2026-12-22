<svg xmlns="http://www.w3.org/2000/svg" width="512" height="512" viewBox="0 0 512 512">
  <title>Flea</title>
  <desc>Flea's nine-band spiral in the theme's foreground on a window tile with a hard shadow.</desc>
  <g transform="translate(256 256) scale(1.2) translate(-256 -256)">
    <!-- The tile; one hard shadow, as Omarchy's own window tiles. -->
    <rect x="84" y="84" width="344" height="344" rx="26" fill="{{ icon_shadow }}" transform="translate(0 8)"/>
    <rect x="84" y="84" width="344" height="344" rx="26" fill="{{ icon_body }}" stroke="{{ icon_edge }}" stroke-width="3"/>
  </g>
  <!-- One band is 512/18 units, exactly 2 px in the dock's 36 px slot. The group's color shows only where a renderer refuses the theme's foreground. -->
  <g fill="{{ icon_main }}">
    <path fill="{{ foreground }}" transform="scale(14.222222)" d="M27 27H9V9H27V23H13V13H23V19H17V17H21V15H15V21H25V11H11V25H27Z"/>
  </g>
</svg>
