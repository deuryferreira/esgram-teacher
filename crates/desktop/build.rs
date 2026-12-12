//! Incrusta el icono de ESGRAM (`brand/icons/icon.ico`) y los datos de versión en `esgram.exe`.

fn main() {
    println!("cargo:rerun-if-changed=../../brand/icons/icon.ico");
    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("../../brand/icons/icon.ico");
        res.set("ProductName", "ESGRAM");
        res.set("FileDescription", "ESGRAM: corrector de tildes");
        if let Err(e) = res.compile() {
            // Sin el SDK de Windows el programa sigue funcionando, solo sin icono en el .exe.
            println!("cargo:warning=no se pudo incrustar el icono: {e}");
        }
    }
}
