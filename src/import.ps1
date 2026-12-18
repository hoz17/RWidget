# Fixed RWidget importer. Only the two paths come from the caller, via the environment.
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.IO.Compression.FileSystem
$zip = [IO.Compression.ZipFile]::OpenRead($env:RWIDGET_ARCHIVE)
try {
    $root = [IO.Path]::GetFullPath($env:RWIDGET_STAGE) + '\'
    $total = 0L
    $count = 0
    $buffer = New-Object byte[] 65536
    if ($zip.Entries.Count -gt 4096) { throw 'Too many entries' }
    foreach ($entry in $zip.Entries) {
        $name = $entry.FullName.Replace('/','\')
        if (!$name.StartsWith('Skins\', [StringComparison]::OrdinalIgnoreCase) -or $name.EndsWith('\')) { continue }
        $name = $name.Substring(6)
        foreach ($part in $name.Split('\')) {
            if (!$part -or $part -match '[:*?"<>|\x00-\x1F]|[. ]$|^(CON|PRN|AUX|NUL|COM[0-9]|LPT[0-9])(\.|$)') {throw 'Unsafe file name'}
        }
        if ([IO.Path]::GetExtension($name) -notin '.ini','.inc','.png','.jpg','.jpeg','.gif','.bmp','.ico','.tif','.tiff','.txt','.ttf','.otf') {continue}
        $path = [IO.Path]::GetFullPath([IO.Path]::Combine($root,$name))
        if (!$path.StartsWith($root, [StringComparison]::OrdinalIgnoreCase)) {throw 'Unsafe path'}
        if ($entry.Length -gt 33554432 -or ($total + $entry.Length) -gt 134217728) {throw 'Package too large'}
        [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($path))
        $src = $entry.Open()
        try {
            $dst = [IO.File]::Open($path, [IO.FileMode]::CreateNew, [IO.FileAccess]::Write)
            try {
                $written = 0L
                while (($n = $src.Read($buffer,0,$buffer.Length)) -gt 0) {
                    $written += $n
                    if ($written -gt $entry.Length) {throw 'Invalid entry size'}
                    $dst.Write($buffer,0,$n)
                }
                if ($written -ne $entry.Length) {throw 'Truncated entry'}
                $total += $written
            } finally { $dst.Dispose() }
        } finally { $src.Dispose() }
        if ([IO.Path]::GetExtension($name) -eq '.ini') { $count++ }
    }
    if (!$count) {throw 'Missing Skins/*.ini'}
} finally { $zip.Dispose() }
