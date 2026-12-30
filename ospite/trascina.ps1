# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 RedRider21
# Aiutante di Bisarca negli ospiti Windows: gira nella sessione dell'utente e fa
# il trascinamento vero sullo schermo. Gli ordini arrivano dall'agente QEMU (che
# e' fuori dalla sessione) nel file "ordine": numero, comando, percorso.
#   lista   quali file si stanno trascinando in questo momento
#   posa    rilascia sotto il puntatore il contenuto della cartella indicata
# Le risposte vanno in risposta-<numero>; "vivo" cambia finche' l'aiutante e' acceso.
# Solo caratteri ASCII: Windows PowerShell legge i file senza BOM con la codifica locale.
$ErrorActionPreference = 'Stop'
$uno = New-Object Threading.Mutex($false, 'Local\BisarcaTrascina')
if (-not $uno.WaitOne(0)) { exit }
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type -Name Mouse -Namespace Bisarca -MemberDefinition '[DllImport("user32.dll")] public static extern void mouse_event(uint f, uint x, uint y, uint d, UIntPtr e); [DllImport("user32.dll")] public static extern short GetAsyncKeyState(int k);'
$qui = $PSScriptRoot
$utf8 = New-Object Text.UTF8Encoding $false
$via = New-Object Drawing.Point -32000, -32000
$stato = @{ ultimo = ''; id = ''; entro = [datetime]::MinValue; giro = 0; giri = 0; posa = $null }

function rispondi($id, $testo) {
    Remove-Item "$qui\risposta-*" -ErrorAction SilentlyContinue
    # il nome definitivo compare solo a file completo
    [IO.File]::WriteAllText("$qui\scrivo-$id", $testo, $utf8)
    [IO.File]::Move("$qui\scrivo-$id", "$qui\risposta-$id")
}

# Finestra sempre aperta ma fuori dallo schermo: portarla sotto il puntatore non
# toglie il fuoco a nessuno, e un trascinamento in corso ci entra.
$f = New-Object Windows.Forms.Form
$f.FormBorderStyle = 'FixedToolWindow'; $f.ShowInTaskbar = $false; $f.TopMost = $true
$f.StartPosition = 'Manual'; $f.Location = $via; $f.Size = New-Object Drawing.Size 200, 200
$f.Opacity = 0.01; $f.AllowDrop = $true
$f.add_DragEnter({
    param($chi, $e)
    $e.Effect = 'None'
    if (-not $stato.id) { return }
    $v = @()
    if ($e.Data.GetDataPresent('FileDrop')) { $v = @($e.Data.GetData('FileDrop')) }
    $id = $stato.id; $stato.id = ''
    $f.Location = $via
    rispondi $id ($v -join "`n")
})
# OLE segue un trascinamento solo con un tasto premuto: lo preme e lo rilascia
# l'aiutante (il mouse vero, sul computer, e' gia' stato lasciato).
function tasto($f) { [Bisarca.Mouse]::mouse_event($f, 0, 0, 0, [UIntPtr]::Zero) }
$f.add_MouseDown({
    if (-not $stato.posa) { return }
    $o = $stato.posa
    $stato.effetto = 'None'
    try {
        $d = New-Object Windows.Forms.DataObject
        $d.SetData('FileDrop', [string[]]@([IO.Directory]::GetFileSystemEntries($o.cartella)))
        $stato.trascina = $true
        [void]$f.DoDragDrop($d, 'Copy')
    } finally { $stato.trascina = $false; $stato.posa = $null; $f.Location = $via }
})
# che cosa farebbe la finestra sotto il puntatore se si rilasciasse adesso
$f.add_GiveFeedback({ param($chi, $e) $stato.effetto = "$($e.Effect)" })

function sotto {
    $p = [Windows.Forms.Cursor]::Position
    $f.Location = New-Object Drawing.Point ($p.X - 100), ($p.Y - 100)
}

function muovi {
    # OLE si accorge delle finestre solo quando il puntatore si muove
    $p = [Windows.Forms.Cursor]::Position
    $stato.giro = 1 - $stato.giro
    $d = if ($p.X -gt 5) { -1 } else { 1 }
    [Windows.Forms.Cursor]::Position = New-Object Drawing.Point ($p.X + $d * (2 * $stato.giro - 1)), $p.Y
}

$t = New-Object Windows.Forms.Timer
$t.Interval = 60
$t.add_Tick({
    try {
        if ($stato.posa) {
            # un passo per giro: via la finestra, qualche movimento, e si rilascia
            $stato.giri++
            if ($stato.trascina) { $f.Location = $via; if ($stato.giri -lt 9) { muovi; return } }
            if ($stato.giri -eq 9) {
                # si risponde prima: chi riceve puo' fermarsi a chiedere se sostituire un file
                if ($stato.trascina) { rispondi $stato.posa.id $stato.effetto }
                tasto 4
            }
            if ($stato.giri -gt 9 -and -not $stato.trascina) { $o = $stato.posa; $stato.posa = $null; $f.Location = $via; rispondi $o.id 'None' }
            return
        }
        if ($stato.id) {
            if ([datetime]::Now -gt $stato.entro) { $id = $stato.id; $stato.id = ''; $f.Location = $via; rispondi $id '' } else { muovi }
            return
        }
        if (-not [IO.File]::Exists("$qui\ordine")) { return }
        $o = [IO.File]::ReadAllText("$qui\ordine", $utf8)
        # l'ultima riga e' un punto: se manca, il file non e' ancora completo
        $r = $o -split "`n"
        if ($o -eq $stato.ultimo -or $r.Count -lt 4 -or $r[3] -ne '.') { return }
        $stato.ultimo = $o
        if ($r[1] -eq 'lista') {
            # lo stato vero del tasto: MouseButtons vede solo i clic sulle proprie finestre
            if ([Bisarca.Mouse]::GetAsyncKeyState(1) -ge 0 -and [Bisarca.Mouse]::GetAsyncKeyState(2) -ge 0) { rispondi $r[0] ''; return }
            $stato.id = $r[0]; $stato.entro = [datetime]::Now.AddMilliseconds(1200)
            sotto
            muovi
        } elseif ($r[1] -eq 'posa') {
            $stato.giri = 0; $stato.posa = @{ id = $r[0]; cartella = $r[2] }
            sotto
            tasto 2
        }
    } catch { }
})
$b = New-Object Windows.Forms.Timer
$b.Interval = 500
$b.add_Tick({ try { [IO.File]::WriteAllText("$qui\vivo", "$PID $([Environment]::TickCount)") } catch { } })
$f.add_Shown({ $f.Location = $via; $t.Start(); $b.Start() })
# un ordine vecchio non va eseguito
try { $stato.ultimo = [IO.File]::ReadAllText("$qui\ordine", $utf8) } catch { }
[Windows.Forms.Application]::Run($f)
