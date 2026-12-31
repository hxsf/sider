# M1 · ARM64 本机历史构建

本轮用 Apple Silicon Mac 构建 macOS 应用和 Windows ARM64 单文件程序。Windows 的 GNU LLVM 交叉链接与原生 MSVC 链接分别验收。下面的命令从源码根目录运行，打包时使用独立工作副本，避免替换已有试用包。

## 核对依赖

[Cargo.toml](../../Cargo.toml) 启用 `rusqlite 0.44.0` 的 `bundled-sqlcipher`。按 [Cargo.lock](../../Cargo.lock) 解析，两个 ARM64 目标均通过 `libsqlite3-sys 0.41.0` 选用 `sqlcipher-src 421.0.0`，内含 SQLCipher 4.21.0 和 SQLite 3.54.1。锁文件还有其他目标的源包版本。核对时要看构建依赖，单看普通依赖会漏掉编入程序的 C 源码。

```sh
cargo tree --frozen --target aarch64-apple-darwin -e normal,build -p libsqlite3-sys
cargo tree --frozen --target aarch64-pc-windows-gnullvm -e normal,build -p libsqlite3-sys
```

离线命令假定已有锁定的包缓存和对应工具链。[上游构建脚本](https://github.com/rusqlite/rusqlite/blob/v0.44.0/libsqlite3-sys/build.rs#L220-L308) 依据宿主、目标及 OpenSSL 环境变量选择加密实现。出货材料随附 [第三方声明](../../THIRD_PARTY_NOTICES.txt)，其中包含 [SQLCipher 社区版许可](https://www.zetetic.net/sqlcipher/license/) 和 Windows 静态 [OpenSSL 许可](https://openssl-library.org/source/license/)。

## Apple Silicon Mac 原生

本轮工具链为 Rust 1.101.0、Xcode 27.3、Apple clang 21.0.0 和 macOS SDK 27.3。检查 `rustc -vV` 的宿主为 `aarch64-apple-darwin`。原生分支使用系统 CommonCrypto，链接 Security 和 CoreFoundation。避免继承其他项目的 OpenSSL 路径或自定义加密实现。

```sh
(
  unset OPENSSL_DIR OPENSSL_INCLUDE_DIR OPENSSL_LIB_DIR LIBSQLITE3_FLAGS LIBSQLITE3_SYS_USE_PKG_CONFIG
  unset AARCH64_APPLE_DARWIN_OPENSSL_DIR AARCH64_APPLE_DARWIN_OPENSSL_INCLUDE_DIR AARCH64_APPLE_DARWIN_OPENSSL_LIB_DIR
  export CARGO_NET_OFFLINE=true CLIPLOOM_SIGN_IDENTITY=-
  /bin/bash scripts/package-macos.sh
  /bin/bash scripts/package-macos.sh --verify
  /usr/bin/otool -L dist/macos/Cliploom.app/Contents/MacOS/Cliploom
)
```

[打包脚本](../../scripts/package-macos.sh) 使用锁文件和 release 配置，设置 `MACOSX_DEPLOYMENT_TARGET=11.0`。该值仅表示部署目标。构建号由 `CLIPLOOM_BUILD_NUMBER` 指定。上例的 ad hoc 签名适合本地验证。文件钥匙串按应用身份控制访问，重新构建、换签或迁移后需单独复测。先核对同一份应用重启时的静默读取，再核对访问被拒后的显式重试。保留原库和原钥匙，避免在命令行或日志暴露密钥。参见 [Apple TN3137](https://developer.apple.com/documentation/technotes/tn3137-on-mac-keychains) 和 [应用身份与钥匙串访问](https://developer.apple.com/forums/thread/115425)。

## 在 Mac 上交叉链接 Windows ARM64

本轮目标为 `aarch64-pc-windows-gnullvm`。本机的 `.stage/` 缓存及辅助工具不随 Git 分发。复建需要准备下列输入，路径写为绝对路径，示例的编译参数按无空格的工具目录展开。

|输入变量|本轮内容|
|---|---|
|`WIN_SYSROOT`|由同版 Rust 1.101.0 的目标 `rust-std` 和 `rust-mingw` 组成的独立副本。在该副本的 `lib/rustlib/aarch64-pc-windows-gnullvm/lib/self-contained/` 中，`libmsvcrt.a` 使用下述 ARM64 CRT 的 `libucrtbase.a` 内容。系统工具链保持原样。|
|`MINGW_ARM64`|MSYS2 CLANGARM64 的 `mingw-w64-clang-aarch64-headers` 和 `-crt`，均为 `14.0.0.r861.g1ab7bf398-1`，提供 `include/` 与 `lib/libadvapi32.a`。|
|`OPENSSL_ARM64`|MSYS2 `mingw-w64-clang-aarch64-openssl 4.1.1-3`，使用同包的 `include/openssl/`，专用 `lib/` 目录仅放静态 `libcrypto.a`。|
|`LLVM_AR`|与 Rust 匹配的 Apple Silicon `llvm-tools-preview` 中的 `llvm-ar`，保留相邻 `../lib/libLLVM.dylib`。链接器使用同版 `rust-lld`。|
|`CLIPLOOM_RES`|由本次清单版本和 [Windows 图标](../../packaging/windows/Cliploom.ico) 生成的 Windows 资源文件，随版本重新生成。|

交叉编译时上游请求链接 `crypto`。GNU 链接器在指定目录中找到静态归档。只把事件日志所需的 `libadvapi32.a` 传给链接器，避免整个 MinGW 库目录优先于目标 UCRT 搜索路径。`_STRICT_STDC` 让 MinGW 的 `time.h` 跳过可选 POSIX 线程声明。

```sh
(
  set -eu
  unset LIBSQLITE3_SYS_USE_PKG_CONFIG LIBSQLITE3_FLAGS RUSTFLAGS CARGO_ENCODED_RUSTFLAGS
  export CARGO_TARGET_DIR="$PWD/.stage/m1/tmp/target-win"
  export CC_aarch64_pc_windows_gnullvm="$(xcrun --no-cache --find clang)"
  export AR_aarch64_pc_windows_gnullvm="$LLVM_AR"
  export CFLAGS_aarch64_pc_windows_gnullvm="--target=aarch64-w64-windows-gnu -D_UCRT -D_STRICT_STDC=1 -isystem $MINGW_ARM64/include"
  export AARCH64_PC_WINDOWS_GNULLVM_OPENSSL_INCLUDE_DIR="$OPENSSL_ARM64/include"
  export AARCH64_PC_WINDOWS_GNULLVM_OPENSSL_LIB_DIR="$OPENSSL_ARM64/lib"
  lld="$(rustc --print sysroot)/lib/rustlib/aarch64-apple-darwin/bin/rust-lld"
  export CARGO_TARGET_AARCH64_PC_WINDOWS_GNULLVM_RUSTFLAGS="--sysroot=$WIN_SYSROOT -Clinker=$lld -Clinker-flavor=ld.lld -Clink-self-contained=yes -Clink-arg=--no-insert-timestamp -Clink-arg=$MINGW_ARM64/lib/libadvapi32.a"
  cargo rustc --frozen --target aarch64-pc-windows-gnullvm --release --bin cliploom -- -Clink-arg="$CLIPLOOM_RES"
  exe="$CARGO_TARGET_DIR/aarch64-pc-windows-gnullvm/release/cliploom.exe"
  pwsh -NoProfile -NonInteractive -File scripts/package-windows.ps1 -VerifyOnly -OutputPath "$exe"
  objdump -p "$exe" | grep -E 'DLL Name:|Delay Import Directory|CryptProtectData|CryptUnprotectData'
)
```

本轮在 Mac 上用 PowerShell 7.7.1 静态核验，`-VerifyOnly` 从 PE 读取架构。交叉链接样本是 ARM64 PE32+ 图形程序，十帧图标与版本核对通过。22 个导入 DLL 均在[原有清单](../../scripts/package-windows.ps1)内，较旧样本新增 `bcrypt.dll`、`crypt32.dll`、`ws2_32.dll`。未见延迟导入、外置 SQLite、SQLCipher 或 OpenSSL DLL。此检查不覆盖运行时动态加载。

## Windows ARM64 原生 MSVC 待验

1. 在独立 Windows ARM64 环境核对 [Visual Studio ARM64 编译组件及 SDK](https://learn.microsoft.com/en-us/windows/arm/add-arm-support)、`aarch64-pc-windows-msvc`、`cl.exe` 和 `link.exe`。预取相同的锁定依赖。
2. 采用与 MSVC ARM64 及静态 CRT 匹配的 OpenSSL 头文件和静态 `libcrypto.lib`。从源构建时可按 [OpenSSL Windows 说明](https://github.com/openssl/openssl/blob/openssl-4.1.1/NOTES-WINDOWS.md) 核对 `VC-WIN64-ARM` 和 `no-shared`。分别设置 `AARCH64_PC_WINDOWS_MSVC_OPENSSL_INCLUDE_DIR`、`AARCH64_PC_WINDOWS_MSVC_OPENSSL_LIB_DIR`。原生 Windows 分支请求 `libcrypto`，需辨别同名 DLL 导入库，检查 CPU 架构、运行库和系统链接项。
3. 在 ARM64 开发者 PowerShell 中运行 `./scripts/package-windows.ps1 -Target aarch64-pc-windows-msvc -Offline`。脚本为 MSVC 指定 `+crt-static`。核对版本、图标、普通和延迟导入，确认仅分发应用 EXE 即可启动。保留失败记录，依赖变化须单独审查。
4. 在隔离账户用合成数据实测用户级 [DPAPI](https://learn.microsoft.com/en-us/windows/win32/api/dpapi/nf-dpapi-cryptprotectdata)、SQLCipher 建库、同一用户重开和查询。再验证错误密钥、密钥缺失与拒绝访问时保留原库、停止自动采集。另查主库、日志、临时文件及恢复目录的明文残留。交叉链接结果不能替代这组验证。
