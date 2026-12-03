using System;
using System.IO;
using System.IO.Compression;

internal static class DinoUnzip
{
    private static int Main(string[] args)
    {
        if (args.Length == 1 && (args[0] == "-v" || args[0] == "--version"))
        {
            Console.WriteLine("dino-unzip 1");
            return 0;
        }
        if (args.Length != 2)
        {
            Console.Error.WriteLine("uso: unzip.exe archivo.zip carpeta");
            return 2;
        }
        try
        {
            var zipPath = Path.GetFullPath(args[0]);
            var dest = Path.GetFullPath(args[1]);
            if (!dest.EndsWith(Path.DirectorySeparatorChar.ToString(), StringComparison.Ordinal))
                dest += Path.DirectorySeparatorChar;
            Directory.CreateDirectory(dest);
            using (var archive = ZipFile.OpenRead(zipPath))
            {
                foreach (var entry in archive.Entries)
                {
                    var name = entry.FullName.Replace('/', Path.DirectorySeparatorChar).Replace('\\', Path.DirectorySeparatorChar);
                    if (name.Length == 0 || name.StartsWith("..", StringComparison.Ordinal) || Path.IsPathRooted(name))
                        continue;
                    var target = Path.GetFullPath(Path.Combine(dest, name));
                    if (!target.StartsWith(dest, StringComparison.OrdinalIgnoreCase))
                        continue;
                    if (string.IsNullOrEmpty(entry.Name) || name.EndsWith(Path.DirectorySeparatorChar.ToString(), StringComparison.Ordinal))
                    {
                        Directory.CreateDirectory(target);
                        continue;
                    }
                    var folder = Path.GetDirectoryName(target);
                    if (!string.IsNullOrEmpty(folder))
                        Directory.CreateDirectory(folder);
                    entry.ExtractToFile(target, true);
                }
            }
            return 0;
        }
        catch (Exception ex)
        {
            Console.Error.WriteLine(ex.Message);
            return 1;
        }
    }
}
