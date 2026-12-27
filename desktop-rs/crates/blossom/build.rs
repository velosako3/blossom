// SPDX-License-Identifier: AGPL-3.0-or-later
//! Gives the Windows program its icon and its name in the task manager.

fn main() {
    println!("cargo:rerun-if-changed=../../../composeApp/icons/blossom.ico");
    #[cfg(windows)]
    winresource::WindowsResource::new()
        .set_icon("../../../composeApp/icons/blossom.ico")
        .set("ProductName", "blossom")
        .set("FileDescription", "blossom")
        .compile()
        .expect("the program's icon");
}
