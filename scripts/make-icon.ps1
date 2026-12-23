# SPDX-License-Identifier: GPL-3.0-or-later
param(
    [string]$AssetsDir = (Join-Path $PSScriptRoot '..\assets')
)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
Add-Type -ReferencedAssemblies System.Drawing @"
using System;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.Drawing.Imaging;

// Glintova mark (v0.5.6, modern flat): blue-to-cyan gradient squircle with a
// clean rounded white play triangle and soft drop shadow, drawn as pure vector
// at 1024x1024 on a transparent canvas (crisp anti-aliased edges at all sizes).
public static class LogoArt {
  const int S = 1024;

  static GraphicsPath Superellipse(float cx, float cy, float rx, float ry, float n) {
    var p = new GraphicsPath();
    int steps = 180;
    var pts = new PointF[steps];
    for (int i = 0; i < steps; i++) {
      double t = i * Math.PI * 2 / steps;
      double c = Math.Cos(t), s = Math.Sin(t);
      double x = Math.Sign(c) * Math.Pow(Math.Abs(c), 2.0 / n) * rx;
      double y = Math.Sign(s) * Math.Pow(Math.Abs(s), 2.0 / n) * ry;
      pts[i] = new PointF(cx + (float)x, cy + (float)y);
    }
    p.AddPolygon(pts);
    return p;
  }

  static float Dist(PointF a, PointF b) {
    float dx = a.X - b.X, dy = a.Y - b.Y;
    return (float)Math.Sqrt(dx * dx + dy * dy);
  }

  static PointF Lerp(PointF a, PointF b, float t) {
    return new PointF(a.X + (b.X - a.X) * t, a.Y + (b.Y - a.Y) * t);
  }

  // Convex polygon with cubic-rounded corners (`d` = tangent distance).
  static GraphicsPath RoundPoly(PointF[] v, float d) {
    var p = new GraphicsPath();
    int n = v.Length;
    var t1 = new PointF[n];
    var t2 = new PointF[n];
    for (int i = 0; i < n; i++) {
      PointF prev = v[(i + n - 1) % n], cur = v[i], next = v[(i + 1) % n];
      float dp = Dist(cur, prev), dn = Dist(cur, next);
      float di = Math.Min(d, Math.Min(dp, dn) * 0.45f);
      t1[i] = Lerp(cur, prev, di / dp);
      t2[i] = Lerp(cur, next, di / dn);
    }
    p.StartFigure();
    p.AddLine(t1[0], t2[0]);
    for (int i = 1; i <= n; i++) {
      int k = i % n;
      PointF c1 = Lerp(t1[k], v[k], 2f / 3f);
      PointF c2 = Lerp(t2[k], v[k], 2f / 3f);
      p.AddBezier(t2[(i - 1) % n], c1, c2, t2[k]);
      if (i < n) p.AddLine(t2[k], t1[k]);
    }
    p.CloseFigure();
    return p;
  }

  // Soft drop shadow: layered translucent round-joined outlines under the path.
  static void Shadow(Graphics g, GraphicsPath path, int dx, int dy, int alpha, float spread) {
    using (var m = new Matrix()) {
      m.Translate(dx, dy);
      for (int i = 3; i >= 1; i--) {
        var sp = (GraphicsPath)path.Clone();
        sp.Transform(m);
        using (var pen = new Pen(Color.FromArgb(alpha / 2, 8, 30, 92), spread * i * 0.9f)) {
          pen.LineJoin = LineJoin.Round;
          g.DrawPath(pen, sp);
        }
        sp.Dispose();
      }
    }
  }

  // Soft radial glow: color at the center fading to transparent at the edge.
  static void Glow(Graphics g, float cx, float cy, float rx, float ry, Color c) {
    using (var p = new GraphicsPath()) {
      p.AddEllipse(cx - rx, cy - ry, rx * 2, ry * 2);
      using (var pg = new PathGradientBrush(p)) {
        pg.CenterColor = c;
        pg.SurroundColors = new Color[] { Color.FromArgb(0, c.R, c.G, c.B) };
        g.FillPath(pg, p);
      }
    }
  }

  public static Bitmap Render() {
    var bmp = new Bitmap(S, S, PixelFormat.Format32bppArgb);
    using (var g = Graphics.FromImage(bmp)) {
      g.Clear(Color.Transparent);
      g.SmoothingMode = SmoothingMode.AntiAlias;
      g.InterpolationMode = InterpolationMode.HighQualityBicubic;
      g.PixelOffsetMode = PixelOffsetMode.HighQuality;
      g.CompositingQuality = CompositingQuality.HighQuality;

      var tile = Superellipse(512, 512, 470, 470, 4.4f);
      // Gradient endpoints sit outside the tile and TileFlipXY mirrors beyond
      // them, so the extreme corners never wrap into the opposite color.
      using (var grad = new LinearGradientBrush(new PointF(60, 30), new PointF(970, 1000), Color.White, Color.White)) {
        grad.WrapMode = WrapMode.TileFlipXY;
        var blend = new ColorBlend(5);
        blend.Positions = new float[] { 0f, 0.28f, 0.55f, 0.80f, 1f };
        blend.Colors = new Color[] {
          Color.FromArgb(255, 70, 124, 255),
          Color.FromArgb(255, 42, 138, 255),
          Color.FromArgb(255, 28, 176, 252),
          Color.FromArgb(255, 34, 212, 236),
          Color.FromArgb(255, 70, 232, 202),
        };
        grad.InterpolationColors = blend;
        g.FillPath(grad, tile);
        g.SetClip(tile, CombineMode.Replace);
        Glow(g, 300, 250, 560, 520, Color.FromArgb(84, 255, 255, 255));
        Glow(g, 830, 770, 430, 430, Color.FromArgb(98, 165, 255, 242));
        Glow(g, 205, 815, 390, 370, Color.FromArgb(44, 20, 58, 205));
        g.ResetClip();
      }
      using (var pen = new Pen(Color.FromArgb(90, 255, 255, 255), 7f)) {
        pen.LineJoin = LineJoin.Round;
        g.DrawPath(pen, tile);
      }
      tile.Dispose();

      // White rounded play triangle (optically centered).
      var tri = new PointF[] {
        new PointF(389, 335),
        new PointF(389, 689),
        new PointF(732, 512),
      };
      using (var tp = RoundPoly(tri, 76f)) {
        Shadow(g, tp, 4, 14, 95, 10);
        using (var wg = new LinearGradientBrush(new RectangleF(360, 300, 400, 440),
                   Color.FromArgb(255, 255, 255, 255), Color.FromArgb(255, 234, 246, 255), 90f)) {
          g.FillPath(wg, tp);
        }
      }
    }
    return bmp;
  }
}
"@

function Resize-Logo([System.Drawing.Image]$src, [int]$size, [string]$path) {
    $bmp = New-Object System.Drawing.Bitmap $size, $size, ([System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
    $g.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::HighQuality
    $g.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::HighQuality
    $g.CompositingMode = [System.Drawing.Drawing2D.CompositingMode]::SourceCopy
    $g.Clear([System.Drawing.Color]::Transparent)
    $g.DrawImage($src, 0, 0, $size, $size)
    $g.Dispose()
    if ($path) { $bmp.Save($path, [System.Drawing.Imaging.ImageFormat]::Png) }
    return $bmp
}

$src = [LogoArt]::Render()
(Resize-Logo $src 512 (Join-Path $AssetsDir 'logo.png')).Dispose()
(Resize-Logo $src 256 (Join-Path $AssetsDir 'icon-256.png')).Dispose()
(Resize-Logo $src 128 (Join-Path $AssetsDir 'icon-128.png')).Dispose()

# Multi-size Windows icon (PNG-compressed entries, Vista+).
$sizes = @(256, 128, 64, 48, 32, 24, 16)
$frames = @()
foreach ($s in $sizes) {
    $b = Resize-Logo $src $s $null
    $ms = New-Object System.IO.MemoryStream
    $b.Save($ms, [System.Drawing.Imaging.ImageFormat]::Png)
    $frames += [pscustomobject]@{ Size = $s; Bytes = $ms.ToArray() }
    $ms.Dispose()
    $b.Dispose()
}
$src.Dispose()

$ico = Join-Path $AssetsDir 'glintova.ico'
$fs = [System.IO.File]::Create($ico)
$bw = New-Object System.IO.BinaryWriter $fs
$bw.Write([uint16]0); $bw.Write([uint16]1); $bw.Write([uint16]$frames.Count)
$offset = 6 + 16 * $frames.Count
foreach ($f in $frames) {
    $s = [int]$f.Size
    $bw.Write([byte]$(if ($s -ge 256) { 0 } else { $s }))
    $bw.Write([byte]$(if ($s -ge 256) { 0 } else { $s }))
    $bw.Write([byte]0); $bw.Write([byte]0)
    $bw.Write([uint16]1); $bw.Write([uint16]32)
    $bw.Write([uint32]$f.Bytes.Length); $bw.Write([uint32]$offset)
    $offset += $f.Bytes.Length
}
foreach ($f in $frames) { $bw.Write([byte[]]$f.Bytes) }
$bw.Flush(); $bw.Close(); $fs.Close()
Write-Host "icons written: logo.png (512), icon-256.png, icon-128.png, glintova.ico ($((Get-Item $ico).Length) bytes, $($frames.Count) sizes, flat vector artwork)"
