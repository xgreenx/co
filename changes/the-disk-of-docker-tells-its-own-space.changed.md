- **The check `docker_disk` goes by the space on Docker's disk,** as the disk tells it. Before, it added up what Docker counts,
  where images that share layers count for each of them, and so told of more than the disk holds. Its row needs `percent`
  alone; `gb` may stay for an earlier version.
