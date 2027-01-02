/* The tables for unwinding. This program ends when something of it breaks, and its report names the place without them.
   The small files of the C library that begin and end a program look for a table, so theirs stay. */
SECTIONS
{
  /DISCARD/ :
  {
    *(EXCLUDE_FILE(*crt1.o *crti.o *crtn.o *crtbegin*.o *crtend*.o) .eh_frame)
    *(.gcc_except_table .gcc_except_table.*)
  }
}
INSERT AFTER .text;
