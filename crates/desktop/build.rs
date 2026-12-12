//! Incrusta el icono de ESGRAM (`brand/icons/icon.ico`) y los datos de versión en `esgram.exe`.

/// DPI por monitor (el efecto y la bandeja salen nítidos) y estilos visuales actuales.
const MANIFEST: &str = r#"<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
    </windowsSettings>
  </application>
</assembly>"#;

fn main() {
    println!("cargo:rerun-if-changed=../../brand/icons/icon.ico");
    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("../../brand/icons/icon.ico");
        res.set_manifest(MANIFEST);
        res.set("ProductName", "ESGRAM");
        res.set("LegalCopyright", "© Deury Ferreira. MIT OR Apache-2.0");
        res.set("FileDescription", "ESGRAM: corrector de tildes");
        if let Err(e) = res.compile() {
            // Sin el SDK de Windows el programa sigue funcionando, solo sin icono en el .exe.
            println!("cargo:warning=no se pudo incrustar el icono: {e}");
        }
    }
}
