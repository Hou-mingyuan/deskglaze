# 运行全部测试；失败时把原因写成注解，不登录也能在运行页面上看到
[Console]::OutputEncoding = [Text.Encoding]::UTF8
$o = cargo test --locked --no-fail-fast 2>&1 | ForEach-Object { "$_" }
$code = $LASTEXITCODE
$o
if ($code) {
    $t = $o -join "`n"
    $i = $t.IndexOf("`nfailures:")
    if ($i -lt 0) { $i = [math]::Max(0, $t.IndexOf("`nerror")) }
    $t = $t.Substring($i)
    if ($t.Length -gt 3500) { $t = $t.Substring(0, 3500) }
    "::error::" + $t.Replace('%', '%25').Replace("`r", '').Replace("`n", '%0A')
}
exit $code
