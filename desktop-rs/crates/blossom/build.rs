// SPDX-License-Identifier: AGPL-3.0-or-later
//! Gives the Windows program its icon and its name in the task manager.

/// Asks for the heap Windows gives its own newer apps, which wastes less. Windows before 10 2004 passes over it.
#[cfg(windows)]
const MANIFEST: &str = r#"<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <heapType xmlns="http://schemas.microsoft.com/SMI/2020/WindowsSettings">SegmentHeap</heapType>
    </windowsSettings>
  </application>
</assembly>"#;

fn main() {
    println!("cargo:rerun-if-changed=../../../composeApp/icons/blossom.ico");
    #[cfg(windows)]
    winresource::WindowsResource::new()
        .set_icon("../../../composeApp/icons/blossom.ico")
        .set("ProductName", "blossom")
        .set("FileDescription", "blossom")
        .set_manifest(MANIFEST)
        .compile()
        .expect("the program's icon");
}
